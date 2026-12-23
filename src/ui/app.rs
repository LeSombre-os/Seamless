//! Application egui de la Phase 2.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use eframe::egui;

use super::backup::{default_backup_path, SettingsBackup};
#[cfg(feature = "phase6")]
use super::phase6::Phase6Ui;
use super::preferences::{default_preferences_path, UiPreferences, ViewMode};

use super::auto_dj::{AutoDjDetails, AutoDjHost, AutoDjRuntime};
use super::library_picker::{
    merge_import_paths, parse_import_paths, picker_start_dir, LibraryPicker, LibraryPickerOutcome,
};
use crate::analysis::{bpm_from_taps, AnalysisResult, BeatGrid};
use crate::audio::backend::{self, AudioOutput, BackendKind};
use crate::audio::decode::{analyze_file, spawn_decoder_controlled, DecoderHandle};
use crate::audio::engine::{CaptureSource, Engine, EngineHandle, DECK_COUNT};
use crate::audio::sampler::{PadConfig, PadMode, SAMPLER_BANKS, SAMPLER_PADS};
use crate::audio::stems::{StemKind, StemsMixer};
use crate::audio::stretch::{self, StretchWorker};
use crate::controller::{
    default_mapping_path, send_led_feedback, HidInput, JogScreen, JogScreenVendor, LuaSandbox,
    MappingAction, MappingStore, MidiInput, MidiMessage, ScriptAction, ScriptEvent,
    VirtualHidBackend, VirtualMidiBackend,
};
use crate::deck::{
    beat_jump_target, default_cue_store_path, load_hot_cues, phase_error, save_hot_cues,
    slice_range, HotCueBank, LoopRoll, PlaybackControl, SlipClock, SyncController, HOT_CUE_SLOTS,
    SLICER_SLICES,
};
use crate::diagnostics::{AudioSnapshot, CounterKind, DiagnosticsMonitor};
use crate::dsp::effects::EffectKind;
use crate::dsp::{CrossfaderCurve, EqBand};
use crate::dvs::{DvsDecoder, DvsPosition, TimecodeFormat, TimecodeGenerator};
use crate::library::auto_dj::{
    resolve_queue_source, AutoDjCommand, AutoDjConfig, AutoDjEvent, AutoDjQueue, AutoDjStatus,
    PlaybackObservation, QueueSource, SelectionMode, TransitionPolicy,
};
use crate::library::automix::{plan_automix, TransitionMode};
use crate::library::background::{BackgroundImporter, ImportUpdate};
use crate::library::youtube::YOUTUBE_MUSIC_TERMS_WARNING;
use crate::library::{
    default_database_path, Crate, Library, Playlist, PlaylistKind, Track, TrackField, TrackSort,
};
use crate::ui::{theme, waveform};

const DECODE_RING_SAMPLES: usize = 96_000;

const DEFAULT_CONTROLLER_SCRIPT: &str = r#"function on_event(e)
  if e.kind == "note" and e.control == 11 then
    deck.play(e.deck or 0)
  elseif e.kind == "note" and e.control == 12 then
    deck.pause(e.deck or 0)
    deck.stop(e.deck or 0)
  elseif e.kind == "cc" and e.control == 7 then
    deck.setPitch(e.deck or 0, (e.value - 64) / 16)
  elseif e.kind == "cc" and e.control == 20 then
    fx.setParam(0, e.value / 127)
  elseif e.kind == "note" and e.control == 36 then
    sampler.trigger(2, 5)
  end
end"#;

fn loop_beats_label(beats: f32) -> String {
    if beats >= 1.0 {
        format!("{} temps", beats.round() as i32)
    } else {
        format!("1/{}", (1.0 / beats).round() as i32)
    }
}

enum DeckAction {
    Load(usize, PathBuf),
    Play(usize),
    Pause(usize),
    Stop(usize),
    Cue(usize),
    Seek(usize, f64),
    SyncChanged,
    SaveCues(usize),
    SaveBeatgrid(usize),
    SamplerTrigger {
        bank: usize,
        pad: usize,
        config: PadConfig,
    },
    SamplerRelease {
        bank: usize,
        pad: usize,
    },
    SamplerCapture {
        bank: usize,
        pad: usize,
        source: CaptureSource,
        seconds: f32,
    },
}

struct AnalysisMessage {
    deck: usize,
    generation: u64,
    result: Result<AnalysisResult, String>,
}

struct DeckUi {
    decoder: Option<DecoderHandle>,
    stretch: Option<StretchWorker>,
    control: Arc<PlaybackControl>,
    path: Option<PathBuf>,
    analysis: Option<AnalysisResult>,
    beatgrid: Option<BeatGrid>,
    tap_times: Vec<Instant>,
    analysis_generation: u64,
    error: Option<String>,
    pitch: f32,
    key_lock: bool,
    sync: bool,
    brake_ms: u32,
    start_ms: u32,
    cues: HotCueBank,
    cue_edit_slot: usize,
    beat_jump_beats: i32,
    loop_in: Option<f64>,
    loop_out: Option<f64>,
    loop_beats: f32,
    loop_roll_beats: f32,
    loop_roll: Option<(LoopRoll, Instant)>,
    scratch: bool,
    scratch_seconds: f32,
    slip: Option<SlipClock>,
    slip_last: Instant,
    slicer_region: Option<(u64, u64)>,
    slicer_held: bool,
    slicer_previous_loop: Option<(u64, u64)>,
    eq_db: [f32; 3],
    filter_knob: f32,
    resonance: f32,
    effect_kind: [EffectKind; 3],
    effect_amount: [f32; 3],
    effect_mix: [f32; 3],
}

impl DeckUi {
    fn new() -> Self {
        Self {
            decoder: None,
            stretch: None,
            control: Arc::new(PlaybackControl::new()),
            path: None,
            analysis: None,
            beatgrid: None,
            tap_times: Vec::new(),
            analysis_generation: 0,
            error: None,
            pitch: 0.0,
            key_lock: true,
            sync: false,
            brake_ms: 250,
            start_ms: 50,
            cues: HotCueBank::new(),
            cue_edit_slot: 0,
            beat_jump_beats: 4,
            loop_in: None,
            loop_out: None,
            loop_beats: 4.0,
            loop_roll_beats: 0.25,
            loop_roll: None,
            scratch: false,
            scratch_seconds: 0.0,
            slip: None,
            slip_last: Instant::now(),
            slicer_region: None,
            slicer_held: false,
            slicer_previous_loop: None,
            eq_db: [0.0; 3],
            filter_knob: 0.0,
            resonance: 0.0,
            effect_kind: [EffectKind::Bypass; 3],
            effect_amount: [0.5; 3],
            effect_mix: [0.0; 3],
        }
    }

    fn advance_slip(&mut self, sample_rate: u32) {
        if let Some(clock) = &mut self.slip {
            let now = Instant::now();
            let dt = now.duration_since(self.slip_last).as_secs_f64();
            self.slip_last = now;
            clock.advance(dt, self.control.current_rate(), sample_rate);
            self.control.set_slip_target(clock.target_frames());
        }
    }

    fn reset_effects(&mut self) {
        self.control.clear_loop();
        self.control.set_scratch(false);
        self.control.set_scratch_offset(0);
        self.control.set_slip(false);
        self.control.set_slip_target(0);
        self.scratch = false;
        self.scratch_seconds = 0.0;
        self.slip = None;
        self.slip_last = Instant::now();
        self.loop_roll = None;
        self.loop_in = None;
        self.loop_out = None;
        self.slicer_region = None;
        self.slicer_held = false;
        self.slicer_previous_loop = None;
    }

    fn stop(&mut self) {
        if let Some(worker) = self.stretch.take() {
            worker.stop();
        }
        if let Some(mut decoder) = self.decoder.take() {
            decoder.stop();
        }
    }

    fn effective_bpm(&self) -> Option<f32> {
        self.beatgrid
            .as_ref()
            .map(BeatGrid::bpm)
            .or_else(|| self.analysis.as_ref().and_then(|analysis| analysis.bpm))
    }

    fn phase_at(&self, seconds: f64) -> Option<f32> {
        if let Some(beatgrid) = &self.beatgrid {
            return beatgrid.phase_at(seconds);
        }
        let bpm = self.effective_bpm()?;
        Some((seconds * bpm as f64 / 60.0).rem_euclid(1.0) as f32)
    }
}

/// Application principale.
pub(crate) struct SeamlessApp {
    engine: EngineHandle,
    orphan_engine: Option<Engine>,
    output: Option<AudioOutput>,
    backend: BackendKind,
    devices: Vec<String>,
    master_device: Option<String>,
    cue_device: Option<String>,
    sample_rate: u32,
    view_mode: ViewMode,
    decks: [DeckUi; DECK_COUNT],
    load_paths: [String; DECK_COUNT],
    sampler_bank: usize,
    sampler_pad_mode: PadMode,
    sampler_master: bool,
    sampler_cue: bool,
    sampler_sync_bpm: bool,
    sampler_capture_pad: usize,
    stems_mixer: StemsMixer,
    stems_eq: bool,
    stems_gain: [f32; 4],
    stems_filter: [f32; 4],
    midi_inbox: Arc<Mutex<VecDeque<MidiMessage>>>,
    midi_outbox: Arc<Mutex<Vec<MidiMessage>>>,
    midi: MidiInput,
    hid_inbox: Arc<Mutex<VecDeque<Vec<u8>>>>,
    hid: HidInput,
    mapping_store: Option<MappingStore>,
    lua: Option<LuaSandbox>,
    lua_script: String,
    controller_status: String,
    dvs_format: TimecodeFormat,
    dvs_speed: f32,
    dvs_result: Option<DvsPosition>,
    analysis_tx: Sender<AnalysisMessage>,
    analysis_rx: Receiver<AnalysisMessage>,
    analysis_generation: u64,
    sync_controllers: [SyncController; 2],
    sync_last: Instant,
    sync_master: u8,
    cue_store_path: Option<PathBuf>,
    library: Option<Library>,
    library_database_path: Option<PathBuf>,
    library_importer: Option<BackgroundImporter>,
    library_error: Option<String>,
    library_import_path: String,
    library_picker: Option<LibraryPicker>,
    library_search: String,
    library_sort_field: TrackField,
    library_sort_desc: bool,
    library_tracks: Vec<Track>,
    library_selected: Option<i64>,
    library_crate_name: String,
    library_playlist_name: String,
    library_playlist_rules: String,
    library_crates: Vec<Crate>,
    library_playlists: Vec<Playlist>,
    library_selected_crate: Option<i64>,
    library_selected_playlist: Option<i64>,
    library_members: Vec<Track>,
    library_rename_name: String,
    library_rules_edit: String,
    library_rules_error: Option<String>,
    library_status: String,
    #[cfg(feature = "phase6")]
    phase6: Phase6Ui,
    diagnostics: DiagnosticsMonitor,
    status: String,
    frames: u32,
    fps: f32,
    fps_since: Instant,
    theme_mode: theme::ThemeMode,
    preferences_path: Option<PathBuf>,
    last_saved_preferences: UiPreferences,
    preferences_error: Option<String>,
    backup_path: String,
    backup_replace_confirm: bool,
    settings_status: String,
    settings_status_is_error: bool,
    auto_dj: Option<AutoDjRuntime>,
    auto_dj_config: AutoDjConfig,
    auto_dj_clock: Instant,
    auto_dj_status: String,
}

impl SeamlessApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let preferences_path = default_preferences_path();
        let preferences = preferences_path
            .as_deref()
            .map(UiPreferences::load)
            .unwrap_or_default();
        theme::apply_theme(&cc.egui_ctx, preferences.theme);
        let (orphan_engine, engine) = Engine::new(48_000.0);
        drop(orphan_engine);
        let (analysis_tx, analysis_rx) = mpsc::channel();
        let mut library_error = None;
        let mut library_database_path = None;
        let library = match default_database_path() {
            Some(path) => match Library::open(&path) {
                Ok(mut library) => {
                    if let Some(store) = default_cue_store_path() {
                        if let Err(error) = library.import_legacy_hot_cues(&store) {
                            library_error = Some(format!("import hot cues TSV : {error}"));
                        }
                    }
                    library_database_path = Some(path);
                    Some(library)
                }
                Err(error) => {
                    library_error = Some(format!("base SQLite : {error}"));
                    None
                }
            },
            None => {
                library_error = Some("répertoire de configuration introuvable".to_string());
                None
            }
        };
        let midi_backend = VirtualMidiBackend::new(&["DDJ-400 (virtuel)"]);
        let midi_inbox = midi_backend.inbox();
        let midi_outbox = midi_backend.outbox();
        let mut midi = MidiInput::new(Box::new(midi_backend));
        let mut controller_status = midi
            .open("DDJ-400 (virtuel)")
            .err()
            .map(|error| format!("Contrôleur MIDI virtuel : {error}"))
            .unwrap_or_else(|| "Contrôleur virtuel DDJ-400 prêt (backend mémoire)".to_string());
        let hid_backend = VirtualHidBackend::new(&["hidraw-DDJ-400 (virtuel)"]);
        let hid_inbox = hid_backend.inbox();
        let mut hid = HidInput::new(Box::new(hid_backend));
        if let Err(error) = hid.open("hidraw-DDJ-400 (virtuel)") {
            controller_status = format!("{controller_status} ; HID : {error}");
        }
        let mapping_store =
            default_mapping_path().and_then(|path| MappingStore::load_or_default(path).ok());
        let lua = LuaSandbox::new(50_000).ok();
        let backup_path = default_backup_path()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let auto_dj_config = library
            .as_ref()
            .and_then(|library| AutoDjConfig::load(library).ok().flatten())
            .unwrap_or_default();
        let mut app = Self {
            engine,
            orphan_engine: None,
            output: None,
            backend: BackendKind::Default,
            devices: Vec::new(),
            master_device: None,
            cue_device: None,
            sample_rate: 48_000,
            view_mode: preferences.view_mode,
            decks: std::array::from_fn(|_| DeckUi::new()),
            load_paths: std::array::from_fn(|_| String::new()),
            sampler_bank: preferences.sampler_bank,
            sampler_pad_mode: preferences.sampler_pad_mode,
            sampler_master: preferences.sampler_master,
            sampler_cue: preferences.sampler_cue,
            sampler_sync_bpm: preferences.sampler_sync_bpm,
            sampler_capture_pad: preferences.sampler_capture_pad,
            stems_mixer: StemsMixer::new(48_000.0),
            stems_eq: preferences.stems_eq,
            stems_gain: preferences.stems_gain,
            stems_filter: preferences.stems_filter,
            midi_inbox,
            midi_outbox,
            midi,
            hid_inbox,
            hid,
            mapping_store,
            lua,
            lua_script: DEFAULT_CONTROLLER_SCRIPT.to_string(),
            controller_status,
            dvs_format: TimecodeFormat::Serato,
            dvs_speed: 1.0,
            dvs_result: None,
            analysis_tx,
            analysis_rx,
            analysis_generation: 0,
            sync_controllers: [
                SyncController::new(0.4, 0.05, 0.02),
                SyncController::new(0.4, 0.05, 0.02),
            ],
            sync_last: Instant::now(),
            sync_master: 0,
            cue_store_path: default_cue_store_path(),
            library,
            library_database_path,
            library_importer: None,
            library_error,
            library_import_path: String::new(),
            library_picker: None,
            library_search: String::new(),
            library_sort_field: TrackField::Artist,
            library_sort_desc: false,
            library_tracks: Vec::new(),
            library_selected: None,
            library_crate_name: String::new(),
            library_playlist_name: String::new(),
            library_playlist_rules: String::new(),
            library_crates: Vec::new(),
            library_playlists: Vec::new(),
            library_selected_crate: None,
            library_selected_playlist: None,
            library_members: Vec::new(),
            library_rename_name: String::new(),
            library_rules_edit: String::new(),
            library_rules_error: None,
            library_status: String::new(),
            #[cfg(feature = "phase6")]
            phase6: Phase6Ui::new(),
            diagnostics: DiagnosticsMonitor::new(),
            status: "Prêt".to_string(),
            frames: 0,
            fps: 0.0,
            fps_since: Instant::now(),
            theme_mode: preferences.theme,
            preferences_path,
            last_saved_preferences: preferences,
            preferences_error: None,
            backup_path,
            backup_replace_confirm: false,
            settings_status: String::new(),
            settings_status_is_error: false,
            auto_dj: None,
            auto_dj_config,
            auto_dj_clock: Instant::now(),
            auto_dj_status: String::new(),
        };
        app.apply_stems_preferences();
        app.refresh_devices();
        app.start_audio();
        app.refresh_library_tracks();
        app.refresh_library_collections();
        app
    }

    fn refresh_library_tracks(&mut self) {
        let sorts = [TrackSort {
            field: self.library_sort_field,
            descending: self.library_sort_desc,
        }];
        let result = self
            .library
            .as_ref()
            .map(|library| library.search_tracks(self.library_search.trim(), &sorts));
        match result {
            Some(Ok(tracks)) => {
                self.library_tracks = tracks;
                self.library_error = None;
            }
            Some(Err(error)) => {
                self.library_tracks.clear();
                self.library_error = Some(format!("recherche bibliothèque : {error}"));
            }
            None => self.library_tracks.clear(),
        }
    }

    fn refresh_library_collections(&mut self) {
        let result = self
            .library
            .as_ref()
            .map(|library| (library.list_crates(), library.list_playlists()));
        match result {
            Some((Ok(crates), Ok(playlists))) => {
                self.library_crates = crates;
                self.library_playlists = playlists;
                if self
                    .library_selected_crate
                    .is_some_and(|id| !self.library_crates.iter().any(|item| item.id == id))
                {
                    self.library_selected_crate = None;
                }
                if self
                    .library_selected_playlist
                    .is_some_and(|id| !self.library_playlists.iter().any(|item| item.id == id))
                {
                    self.library_selected_playlist = None;
                }
            }
            Some((Err(error), _)) | Some((_, Err(error))) => {
                self.library_crates.clear();
                self.library_playlists.clear();
                self.library_error = Some(format!("collections bibliothèque : {error}"));
            }
            None => {
                self.library_crates.clear();
                self.library_playlists.clear();
            }
        }
        self.refresh_library_members();
    }

    fn refresh_library_members(&mut self) {
        let result = match (
            self.library.as_ref(),
            self.library_selected_playlist,
            self.library_selected_crate,
        ) {
            (Some(library), Some(playlist_id), _) => Some(library.playlist_tracks(playlist_id)),
            (Some(library), None, Some(crate_id)) => Some(library.crate_tracks(crate_id)),
            _ => None,
        };
        match result {
            Some(Ok(tracks)) => self.library_members = tracks,
            Some(Err(error)) => {
                self.library_members.clear();
                self.library_error = Some(format!("membres collection : {error}"));
            }
            None => self.library_members.clear(),
        }
    }

    fn start_library_import(&mut self, paths: Vec<PathBuf>) {
        if self.library.is_none() {
            self.library_status = "Base SQLite indisponible".to_string();
            return;
        }
        if self.library_importer.is_some() {
            self.library_status = "Import déjà en cours".to_string();
            return;
        }
        let Some(database_path) = self.library_database_path.clone() else {
            self.library_status = "Base SQLite indisponible".to_string();
            return;
        };
        if paths.is_empty() {
            self.library_status = "Aucun chemin à importer".to_string();
            return;
        }
        self.library_status = format!("Import en cours : {} chemin(s)", paths.len());
        self.library_importer = Some(BackgroundImporter::spawn(database_path, paths));
    }

    fn poll_library_import(&mut self) {
        let mut updates = Vec::new();
        if let Some(importer) = self.library_importer.as_ref() {
            while let Some(update) = importer.try_recv() {
                let terminal =
                    matches!(update, ImportUpdate::Finished(_) | ImportUpdate::Failed(_));
                updates.push(update);
                if terminal {
                    break;
                }
            }
        }
        for update in updates {
            match update {
                ImportUpdate::Progress(progress) => {
                    self.library_status = format!(
                        "Import en cours : {}/{} scannés, {} ajoutés, {} doublons, {} erreurs",
                        progress.scanned,
                        progress.total,
                        progress.imported,
                        progress.duplicates,
                        progress.failed
                    );
                }
                ImportUpdate::Finished(report) => {
                    self.library_importer = None;
                    self.library_status = format!(
                        "Import : {} scannés, {} ajoutés, {} doublons, {} erreurs",
                        report.scanned, report.imported, report.duplicates, report.failed
                    );
                    self.refresh_library_tracks();
                    self.refresh_library_collections();
                    if !report.errors.is_empty() {
                        let message = format!("Import : {}", report.errors.join(" ; "));
                        self.library_error = Some(match self.library_error.take() {
                            Some(existing) => format!("{existing} ; {message}"),
                            None => message,
                        });
                    }
                }
                ImportUpdate::Failed(error) => {
                    self.library_importer = None;
                    self.library_status = format!("Import impossible : {error}");
                    self.refresh_library_tracks();
                    self.refresh_library_collections();
                }
            }
        }
    }

    fn refresh_devices(&mut self) {
        self.devices = backend::list_output_devices(self.backend).unwrap_or_default();
        self.devices.sort();
    }

    fn start_audio(&mut self) {
        self.output = None;
        self.orphan_engine = None;
        self.analysis_generation = self.analysis_generation.wrapping_add(1);
        for deck in &mut self.decks {
            deck.stop();
            deck.control = Arc::new(PlaybackControl::new());
            deck.control.set_brake_ms(deck.brake_ms);
            deck.control.set_start_ms(deck.start_ms);
            deck.path = None;
            deck.analysis = None;
            deck.beatgrid = None;
            deck.tap_times.clear();
            deck.analysis_generation = self.analysis_generation;
            deck.pitch = 0.0;
            deck.key_lock = true;
            deck.sync = false;
            deck.cues = HotCueBank::new();
            deck.cue_edit_slot = 0;
            deck.reset_effects();
            deck.error = None;
        }
        for controller in &mut self.sync_controllers {
            controller.reset();
        }
        self.sync_last = Instant::now();
        self.sync_master = 0;
        match backend::start_output(
            self.backend,
            self.master_device.as_deref(),
            self.cue_device.as_deref(),
            |rate| Engine::new(rate as f32),
        ) {
            Ok((output, handle)) => {
                self.sample_rate = output.sample_rate();
                self.engine = handle;
                self.status = format!(
                    "Sortie {} · {} Hz · master {}",
                    output.backend(),
                    output.sample_rate(),
                    output.master_device()
                );
                self.output = Some(output);
            }
            Err(error) => {
                let (orphan, handle) = Engine::new(48_000.0);
                self.orphan_engine = Some(orphan);
                self.engine = handle;
                self.sample_rate = 48_000;
                self.status = format!("Sortie audio indisponible : {error}");
                for deck in &mut self.decks {
                    deck.error = Some("aucune sortie audio active".to_string());
                }
            }
        }
    }

    fn load_deck(&mut self, index: usize, path: PathBuf) {
        let index = index.min(DECK_COUNT - 1);
        if self.output.is_none() {
            self.decks[index].error = Some("démarrez d'abord la sortie audio".to_string());
            self.status = "Aucune sortie audio active".to_string();
            return;
        }
        let same_path = self.decks[index].path.as_deref() == Some(path.as_path());
        let needs_analysis = !same_path || self.decks[index].analysis.is_none();
        self.decks[index].stop();
        self.decks[index].reset_effects();
        if !same_path {
            self.decks[index].analysis = None;
            self.decks[index].beatgrid = None;
            self.decks[index].tap_times.clear();
            self.decks[index].cues = HotCueBank::new();
            self.decks[index].cue_edit_slot = 0;
            let _ = self.engine.set_track_info(index, None);
        }
        self.decks[index].error = None;
        self.decks[index].control.set_braking(false);
        self.decks[index].control.set_seek_handshake(true);
        let control = Arc::clone(&self.decks[index].control);
        match spawn_decoder_controlled(
            &path,
            self.sample_rate,
            DECODE_RING_SAMPLES,
            Some(Arc::clone(&control)),
        ) {
            Ok(mut decoder) => {
                let Some(consumer) = decoder.take_consumer() else {
                    self.decks[index].error = Some("décodeur sans consommateur".to_string());
                    return;
                };
                let (consumer, worker) = match stretch::spawn(consumer, self.sample_rate, control) {
                    Ok(result) => result,
                    Err(error) => {
                        self.decks[index].error = Some(error.to_string());
                        decoder.stop();
                        return;
                    }
                };
                if self.engine.attach_deck(index, consumer).is_err() {
                    self.decks[index].error = Some("file de commandes audio saturée".to_string());
                    worker.stop();
                    decoder.stop();
                    return;
                }
                self.decks[index].stretch = Some(worker);
                self.decks[index].decoder = Some(decoder);
                self.decks[index].path = Some(path.clone());
                if !same_path {
                    if let Some(library) = self.library.as_ref() {
                        match library.load_hot_cues(&path) {
                            Ok(cues) => self.decks[index].cues = cues,
                            Err(error) => {
                                self.decks[index].error =
                                    Some(format!("chargement hot cues : {error}"));
                            }
                        }
                        match library.load_beatgrid(&path) {
                            Ok(grid) => self.decks[index].beatgrid = grid,
                            Err(error) => {
                                self.decks[index].error =
                                    Some(format!("chargement beatgrid : {error}"));
                            }
                        }
                    } else if let Some(store) = self.cue_store_path.as_deref() {
                        self.decks[index].cues = load_hot_cues(store, &path);
                    }
                }
                self.status = format!("Chargement de {}", path.display());
                if needs_analysis {
                    self.analysis_generation = self.analysis_generation.wrapping_add(1);
                    self.decks[index].analysis_generation = self.analysis_generation;
                    self.spawn_analysis(index, path, self.analysis_generation);
                }
            }
            Err(error) => {
                self.decks[index].error = Some(error.to_string());
                self.status = format!("Impossible de charger {} : {error}", path.display());
            }
        }
    }

    fn spawn_analysis(&self, index: usize, path: PathBuf, generation: u64) {
        let sender = self.analysis_tx.clone();
        let _ = thread::Builder::new()
            .name("seamless-analysis".to_string())
            .spawn(move || {
                let result = analyze_file(&path).map_err(|error| error.to_string());
                let _ = sender.send(AnalysisMessage {
                    deck: index,
                    generation,
                    result,
                });
            });
    }

    fn apply_tempo_sync(&mut self) {
        let Some((master, follower)) = self.engine.sync_pair() else {
            return;
        };
        self.decks[master].control.set_sync_correction(0.0);
        let Some(master_bpm) = self.decks[master].effective_bpm() else {
            return;
        };
        let Some(follower_bpm) = self.decks[follower].effective_bpm() else {
            return;
        };
        let master_rate = self.decks[master].control.current_rate().max(0.01);
        let semitones =
            (12.0 * (master_bpm * master_rate / follower_bpm).log2()).clamp(-12.0, 12.0);
        self.decks[follower].pitch = semitones;
        self.decks[follower].control.set_pitch_semitones(semitones);

        if !(self.engine.deck_playing(master) && self.engine.deck_playing(follower)) {
            self.sync_controllers[0].reset();
            self.sync_controllers[1].reset();
            self.sync_last = Instant::now();
            self.decks[follower].control.set_sync_correction(0.0);
            return;
        }
        let sample_rate = self.sample_rate.max(1) as f64;
        let master_seconds =
            self.decks[master].control.audible_position_frames() as f64 / sample_rate;
        let follower_seconds =
            self.decks[follower].control.audible_position_frames() as f64 / sample_rate;
        let Some(master_phase) = self.decks[master].phase_at(master_seconds) else {
            return;
        };
        let Some(follower_phase) = self.decks[follower].phase_at(follower_seconds) else {
            return;
        };
        let error = phase_error(master_phase, follower_phase);
        let now = Instant::now();
        let dt = now.duration_since(self.sync_last).as_secs_f32().min(0.1);
        self.sync_last = now;
        let correction = self.sync_controllers[follower].update(error, dt);
        self.decks[follower].control.set_sync_correction(correction);
    }

    fn update_analysis(&mut self) {
        while let Ok(message) = self.analysis_rx.try_recv() {
            let mut track_bpm = None;
            let mut generated_beatgrid = None;
            if let Some(deck) = self.decks.get_mut(message.deck) {
                if deck.analysis_generation != message.generation {
                    continue;
                }
                match message.result {
                    Ok(result) => {
                        if deck.beatgrid.is_none() {
                            if let Some(grid) =
                                BeatGrid::from_analysis(result.first_beat_seconds, result.bpm)
                            {
                                deck.beatgrid = Some(grid.clone());
                                generated_beatgrid = Some(grid);
                            }
                            deck.tap_times.clear();
                        }
                        track_bpm = Some(result.bpm);
                        deck.analysis = Some(result);
                        deck.error = None;
                    }
                    Err(error) => deck.error = Some(error),
                }
            }
            if let Some(grid) = generated_beatgrid {
                let path = self.decks[message.deck].path.clone();
                if let (Some(library), Some(path)) = (self.library.as_mut(), path.as_deref()) {
                    if let Err(error) = library.save_beatgrid(path, &grid) {
                        self.decks[message.deck].error =
                            Some(format!("sauvegarde beatgrid : {error}"));
                    }
                }
            }
            if let Some(bpm) = track_bpm {
                let _ = self.engine.set_track_info(message.deck, bpm);
            }
            if self.auto_dj.is_some() && track_bpm.is_some() {
                let has_beatgrid = self
                    .decks
                    .get(message.deck)
                    .is_some_and(|deck| deck.beatgrid.is_some());
                self.auto_dj_send(AutoDjEvent::AnalysisReady {
                    deck: message.deck,
                    bpm: track_bpm.flatten(),
                    has_beatgrid,
                });
            }
        }
    }

    fn apply_actions(&mut self, actions: Vec<DeckAction>) {
        for action in actions {
            if self.output.is_none()
                && matches!(
                    action,
                    DeckAction::Play(_)
                        | DeckAction::Pause(_)
                        | DeckAction::Stop(_)
                        | DeckAction::Seek(_, _)
                )
            {
                self.status = "Aucune sortie audio active".to_string();
                continue;
            }
            match action {
                DeckAction::Load(index, path) => self.load_deck(index, path),
                DeckAction::SyncChanged => {
                    if let Err(error) = self
                        .engine
                        .set_sync([self.decks[0].sync, self.decks[1].sync], self.sync_master)
                    {
                        self.status = format!("Sync : {error}");
                    }
                }
                DeckAction::Play(index) => {
                    self.decks[index].control.set_braking(false);
                    match self.engine.play(index) {
                        Ok(()) => self.status = format!("Deck {} : lecture", deck_name(index)),
                        Err(error) => self.status = format!("Deck {} : {error}", deck_name(index)),
                    }
                }
                DeckAction::Pause(index) => match self.engine.pause(index) {
                    Ok(()) => self.status = format!("Deck {} : pause", deck_name(index)),
                    Err(error) => self.status = format!("Deck {} : {error}", deck_name(index)),
                },
                DeckAction::Stop(index) => {
                    self.decks[index].control.set_braking(true);
                    let frames =
                        self.decks[index].brake_ms as usize * self.sample_rate as usize / 1_000;
                    match self.engine.brake(index, frames) {
                        Ok(()) => {
                            self.status = format!("Deck {} : freinage", deck_name(index));
                        }
                        Err(error) => self.status = format!("Deck {} : {error}", deck_name(index)),
                    }
                }
                DeckAction::Cue(index) => {
                    if let Some(path) = self.decks[index].path.clone() {
                        self.load_deck(index, path);
                        self.status = format!("Deck {} : cue au début", deck_name(index));
                    } else {
                        self.status = format!("Deck {} : aucune piste chargée", deck_name(index));
                    }
                }
                DeckAction::Seek(index, seconds) => {
                    let frames = (seconds.max(0.0) * self.sample_rate as f64) as u64;
                    self.decks[index].control.request_seek(frames);
                    self.status =
                        format!("Deck {} : seek {:.1} s", deck_name(index), seconds.max(0.0));
                }
                DeckAction::SaveCues(index) => {
                    let path = self.decks[index].path.clone();
                    let cues = self.decks[index].cues.clone();
                    let result = if let Some(library) = self.library.as_mut() {
                        path.as_deref().map(|path| {
                            library
                                .save_hot_cues(path, &cues)
                                .map_err(|error| error.to_string())
                        })
                    } else {
                        match (self.cue_store_path.as_deref(), path.as_deref()) {
                            (Some(store), Some(path)) => Some(
                                save_hot_cues(store, path, &cues)
                                    .map_err(|error| error.to_string()),
                            ),
                            _ => None,
                        }
                    };
                    match result {
                        Some(Ok(())) => {
                            self.decks[index].error = None;
                            self.status =
                                format!("Deck {} : hot cues enregistrés", deck_name(index));
                        }
                        Some(Err(error)) => {
                            let message = format!("sauvegarde hot cues : {error}");
                            self.decks[index].error = Some(message.clone());
                            self.status = format!("Deck {} : {message}", deck_name(index));
                        }
                        None => {}
                    }
                }
                DeckAction::SaveBeatgrid(index) => {
                    let path = self.decks[index].path.clone();
                    let grid = self.decks[index].beatgrid.clone();
                    let result = match (self.library.as_mut(), path.as_deref(), grid.as_ref()) {
                        (Some(library), Some(path), Some(grid)) => {
                            Some(library.save_beatgrid(path, grid))
                        }
                        _ => None,
                    };
                    match result {
                        Some(Ok(())) => {
                            self.decks[index].error = None;
                            self.status =
                                format!("Deck {} : beatgrid enregistrée", deck_name(index));
                        }
                        Some(Err(error)) => {
                            let message = format!("sauvegarde beatgrid : {error}");
                            self.decks[index].error = Some(message.clone());
                            self.status = format!("Deck {} : {message}", deck_name(index));
                        }
                        None => {}
                    }
                }
                DeckAction::SamplerTrigger { bank, pad, config } => {
                    let result = self
                        .engine
                        .set_sampler_config(bank, pad, config)
                        .and_then(|()| self.engine.trigger_sampler(bank, pad, 1.0));
                    if let Err(error) = result {
                        self.status = format!("Sampler : {error}");
                    } else {
                        self.status = format!("Sampler : pad {} / banque {}", pad + 1, bank + 1);
                    }
                }
                DeckAction::SamplerRelease { bank, pad } => {
                    if let Err(error) = self.engine.release_sampler(bank, pad) {
                        self.status = format!("Sampler : {error}");
                    }
                }
                DeckAction::SamplerCapture {
                    bank,
                    pad,
                    source,
                    seconds,
                } => {
                    let frames = (seconds.max(0.05) * self.sample_rate as f32) as usize;
                    match self.engine.start_sampler_capture(bank, pad, source, frames) {
                        Ok(()) => {
                            self.status = format!(
                                "Loop Recorder : pad {} / banque {} pendant {:.1} s",
                                pad + 1,
                                bank + 1,
                                seconds.max(0.05)
                            );
                        }
                        Err(error) => self.status = format!("Loop Recorder : {error}"),
                    }
                }
            }
        }
    }

    fn library_picker_window(&mut self, ctx: &egui::Context) {
        let outcome = self.library_picker.as_mut().map(|picker| picker.show(ctx));
        match outcome {
            Some(LibraryPickerOutcome::Open) | None => {}
            Some(LibraryPickerOutcome::Close) => self.library_picker = None,
            Some(LibraryPickerOutcome::Add(paths)) => {
                if !paths.is_empty() {
                    self.library_import_path =
                        merge_import_paths(&self.library_import_path, &paths);
                    self.library_status = format!(
                        "{} chemin(s) prêt(s) à importer",
                        parse_import_paths(&self.library_import_path).len()
                    );
                }
                self.library_picker = None;
            }
        }
    }

    fn library_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<DeckAction>) {
        ui.label("Chemins à importer (un fichier ou dossier par ligne)");
        ui.add(
            egui::TextEdit::multiline(&mut self.library_import_path)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Collez un ou plusieurs chemins, ou utilisez Parcourir…"),
        );
        ui.horizontal(|ui| {
            if ui.button("Importer").clicked() {
                let paths = parse_import_paths(&self.library_import_path);
                if paths.is_empty() {
                    self.library_status = "Indiquez au moins un chemin à importer".to_string();
                } else {
                    self.start_library_import(paths);
                }
            }
            if ui.button("Parcourir…").clicked() {
                let start_dir = picker_start_dir(&self.library_import_path);
                self.library_picker = Some(LibraryPicker::open(start_dir));
            }
            ui.label("Fichiers et dossiers acceptés ; les chemins entre guillemets sont reconnus.");
        });

        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.label("Recherche");
            if ui.text_edit_singleline(&mut self.library_search).changed() {
                refresh = true;
            }
            let previous_field = self.library_sort_field;
            egui::ComboBox::from_id_salt("library-sort")
                .selected_text(track_field_label(self.library_sort_field))
                .show_ui(ui, |ui| {
                    for field in [
                        TrackField::Title,
                        TrackField::Artist,
                        TrackField::Album,
                        TrackField::Bpm,
                        TrackField::Key,
                        TrackField::Energy,
                        TrackField::Duration,
                        TrackField::Added,
                    ] {
                        ui.selectable_value(
                            &mut self.library_sort_field,
                            field,
                            track_field_label(field),
                        );
                    }
                });
            if previous_field != self.library_sort_field {
                refresh = true;
            }
            if ui
                .checkbox(&mut self.library_sort_desc, "Décroissant")
                .changed()
            {
                refresh = true;
            }
        });
        if refresh {
            self.refresh_library_tracks();
        }

        ui.label(format!("{} piste(s)", self.library_tracks.len()));
        egui::ScrollArea::vertical()
            .max_height(160.0)
            .show(ui, |ui| {
                let tracks = self.library_tracks.clone();
                for track in tracks {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(
                                self.library_selected == Some(track.id),
                                track_label(&track),
                            )
                            .clicked()
                        {
                            self.library_selected = Some(track.id);
                        }
                        if theme::button_small(ui, "A").clicked() {
                            actions.push(DeckAction::Load(0, PathBuf::from(&track.path)));
                        }
                        if theme::button_small(ui, "B").clicked() {
                            actions.push(DeckAction::Load(1, PathBuf::from(&track.path)));
                        }
                    });
                }
            });

        ui.horizontal(|ui| {
            ui.label("Crate");
            ui.text_edit_singleline(&mut self.library_crate_name);
            if ui.button("Créer").clicked() {
                let name = self.library_crate_name.clone();
                let result = self
                    .library
                    .as_mut()
                    .map(|library| library.create_crate(&name));
                let status = match result {
                    Some(Ok(id)) => {
                        self.library_crate_name.clear();
                        self.library_selected_crate = Some(id);
                        self.library_selected_playlist = None;
                        self.library_rules_error = None;
                        self.refresh_library_collections();
                        self.library_rename_name = self
                            .library_crates
                            .iter()
                            .find(|item| item.id == id)
                            .map(|item| item.name.clone())
                            .unwrap_or_default();
                        format!("Crate #{id} créé")
                    }
                    Some(Err(error)) => format!("Crate : {error}"),
                    None => "Base SQLite indisponible".to_string(),
                };
                self.library_status = status;
            }
        });
        let crates = self.library_crates.clone();
        ui.label(format!("{} crate(s)", crates.len()));
        egui::ScrollArea::vertical()
            .id_salt("library-crates")
            .max_height(90.0)
            .show(ui, |ui| {
                for item in crates {
                    if ui
                        .selectable_label(self.library_selected_crate == Some(item.id), &item.name)
                        .clicked()
                    {
                        self.library_selected_crate = Some(item.id);
                        self.library_selected_playlist = None;
                        self.library_rename_name = item.name.clone();
                        self.library_rules_edit.clear();
                        self.library_rules_error = None;
                        self.refresh_library_members();
                    }
                }
            });
        if let Some(crate_id) = self.library_selected_crate {
            ui.horizontal(|ui| {
                ui.label("Renommer le crate");
                ui.text_edit_singleline(&mut self.library_rename_name);
                if ui.button("Renommer").clicked() {
                    let name = self.library_rename_name.clone();
                    let result = self
                        .library
                        .as_mut()
                        .map(|library| library.rename_crate(crate_id, &name));
                    let status = match result {
                        Some(Ok(())) => {
                            self.refresh_library_collections();
                            "Crate renommé".to_string()
                        }
                        Some(Err(error)) => format!("Crate : {error}"),
                        None => "Base SQLite indisponible".to_string(),
                    };
                    self.library_status = status;
                }
                if ui.button("Supprimer").clicked() {
                    let result = self
                        .library
                        .as_mut()
                        .map(|library| library.delete_crate(crate_id));
                    let status = match result {
                        Some(Ok(())) => {
                            self.library_selected_crate = None;
                            self.library_rename_name.clear();
                            self.refresh_library_collections();
                            "Crate supprimé".to_string()
                        }
                        Some(Err(error)) => format!("Crate : {error}"),
                        None => "Base SQLite indisponible".to_string(),
                    };
                    self.library_status = status;
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Ajouter la piste sélectionnée").clicked() {
                    let result = match (self.library.as_mut(), self.library_selected) {
                        (Some(library), Some(track_id)) => {
                            Some(library.add_track_to_crate(crate_id, track_id))
                        }
                        _ => None,
                    };
                    let status = match result {
                        Some(Ok(())) => {
                            self.refresh_library_members();
                            "Piste ajoutée au crate".to_string()
                        }
                        Some(Err(error)) => format!("Crate : {error}"),
                        None => "Sélectionnez une piste de la bibliothèque".to_string(),
                    };
                    self.library_status = status;
                }
            });
            let members = self.library_members.clone();
            for track in members {
                ui.horizontal(|ui| {
                    ui.label(track_label(&track));
                    if theme::button_small(ui, "Retirer").clicked() {
                        let result = self
                            .library
                            .as_mut()
                            .map(|library| library.remove_track_from_crate(crate_id, track.id));
                        let status = match result {
                            Some(Ok(())) => {
                                self.refresh_library_members();
                                "Piste retirée du crate".to_string()
                            }
                            Some(Err(error)) => format!("Crate : {error}"),
                            None => "Base SQLite indisponible".to_string(),
                        };
                        self.library_status = status;
                    }
                });
            }
        }

        ui.horizontal(|ui| {
            ui.label("Playlist");
            ui.text_edit_singleline(&mut self.library_playlist_name);
            ui.label("Règles");
            ui.text_edit_singleline(&mut self.library_playlist_rules);
            if ui.button("Créer manuelle").clicked() {
                let name = self.library_playlist_name.clone();
                let result = self
                    .library
                    .as_mut()
                    .map(|library| library.create_playlist(&name, PlaylistKind::Manual, None));
                let status = match result {
                    Some(Ok(id)) => {
                        self.library_playlist_name.clear();
                        self.library_playlist_rules.clear();
                        self.library_selected_playlist = Some(id);
                        self.library_selected_crate = None;
                        self.library_rename_name = name.trim().to_string();
                        self.library_rules_edit.clear();
                        self.library_rules_error = None;
                        self.refresh_library_collections();
                        format!("Playlist #{id} créée")
                    }
                    Some(Err(error)) => format!("Playlist : {error}"),
                    None => "Base SQLite indisponible".to_string(),
                };
                self.library_status = status;
            }
            if ui.button("Créer smart").clicked() {
                let name = self.library_playlist_name.clone();
                let rules = self.library_playlist_rules.clone();
                let result = self.library.as_mut().map(|library| {
                    library.create_playlist(&name, PlaylistKind::Smart, Some(&rules))
                });
                let status = match result {
                    Some(Ok(id)) => {
                        self.library_playlist_name.clear();
                        self.library_playlist_rules.clear();
                        self.library_selected_playlist = Some(id);
                        self.library_selected_crate = None;
                        self.library_rename_name = name.trim().to_string();
                        self.library_rules_edit = rules.trim().to_string();
                        self.library_rules_error = None;
                        self.refresh_library_collections();
                        format!("Smart playlist #{id} créée")
                    }
                    Some(Err(error)) => format!("Playlist : {error}"),
                    None => "Base SQLite indisponible".to_string(),
                };
                self.library_status = status;
            }
        });
        let playlists = self.library_playlists.clone();
        ui.label(format!("{} playlist(s)", playlists.len()));
        egui::ScrollArea::vertical()
            .id_salt("library-playlists")
            .max_height(90.0)
            .show(ui, |ui| {
                for item in playlists {
                    let label = match item.kind {
                        PlaylistKind::Manual => item.name.clone(),
                        PlaylistKind::Smart => format!("{} (smart)", item.name),
                    };
                    if ui
                        .selectable_label(self.library_selected_playlist == Some(item.id), label)
                        .clicked()
                    {
                        self.library_selected_playlist = Some(item.id);
                        self.library_selected_crate = None;
                        self.library_rename_name = item.name.clone();
                        self.library_rules_edit = item.rules.clone().unwrap_or_default();
                        self.library_rules_error = None;
                        self.refresh_library_members();
                    }
                }
            });
        if let Some(playlist_id) = self.library_selected_playlist {
            let selected = self
                .library_playlists
                .iter()
                .find(|item| item.id == playlist_id)
                .cloned();
            if let Some(playlist) = selected {
                ui.horizontal(|ui| {
                    ui.label("Renommer la playlist");
                    ui.text_edit_singleline(&mut self.library_rename_name);
                    if ui.button("Renommer").clicked() {
                        let name = self.library_rename_name.clone();
                        let result = self
                            .library
                            .as_mut()
                            .map(|library| library.rename_playlist(playlist_id, &name));
                        let status = match result {
                            Some(Ok(())) => {
                                self.refresh_library_collections();
                                "Playlist renommée".to_string()
                            }
                            Some(Err(error)) => format!("Playlist : {error}"),
                            None => "Base SQLite indisponible".to_string(),
                        };
                        self.library_status = status;
                    }
                    if ui.button("Supprimer").clicked() {
                        let result = self
                            .library
                            .as_mut()
                            .map(|library| library.delete_playlist(playlist_id));
                        let status = match result {
                            Some(Ok(())) => {
                                self.library_selected_playlist = None;
                                self.library_rename_name.clear();
                                self.library_rules_edit.clear();
                                self.library_rules_error = None;
                                self.refresh_library_collections();
                                "Playlist supprimée".to_string()
                            }
                            Some(Err(error)) => format!("Playlist : {error}"),
                            None => "Base SQLite indisponible".to_string(),
                        };
                        self.library_status = status;
                    }
                });
                if playlist.kind == PlaylistKind::Smart {
                    ui.label("Règles de la playlist intelligente");
                    ui.add(
                        egui::TextEdit::multiline(&mut self.library_rules_edit)
                            .desired_rows(2)
                            .code_editor(),
                    );
                    if ui.button("Enregistrer les règles").clicked() {
                        let rules = self.library_rules_edit.clone();
                        let result = self
                            .library
                            .as_mut()
                            .map(|library| library.update_playlist_rules(playlist_id, &rules));
                        match result {
                            Some(Ok(())) => {
                                self.library_rules_error = None;
                                self.refresh_library_collections();
                                self.library_status =
                                    "Règles de la playlist mises à jour".to_string();
                            }
                            Some(Err(error)) => {
                                let message = format!("Règles : {error}");
                                self.library_rules_error = Some(message.clone());
                                self.library_status = message;
                            }
                            None => {
                                self.library_rules_error =
                                    Some("Base SQLite indisponible".to_string());
                                self.library_status = "Base SQLite indisponible".to_string();
                            }
                        }
                    }
                    if let Some(error) = &self.library_rules_error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                } else {
                    ui.horizontal(|ui| {
                        if ui.button("Ajouter la piste sélectionnée").clicked() {
                            let result = match (self.library.as_mut(), self.library_selected) {
                                (Some(library), Some(track_id)) => {
                                    Some(library.add_track_to_playlist(playlist_id, track_id))
                                }
                                _ => None,
                            };
                            let status = match result {
                                Some(Ok(())) => {
                                    self.refresh_library_members();
                                    "Piste ajoutée à la playlist".to_string()
                                }
                                Some(Err(error)) => format!("Playlist : {error}"),
                                None => "Sélectionnez une piste de la bibliothèque".to_string(),
                            };
                            self.library_status = status;
                        }
                    });
                }
                let members = self.library_members.clone();
                ui.label(format!("{} piste(s) dans la sélection", members.len()));
                for track in members {
                    ui.horizontal(|ui| {
                        ui.label(track_label(&track));
                        if playlist.kind == PlaylistKind::Manual
                            && theme::button_small(ui, "Retirer").clicked()
                        {
                            let result = self.library.as_mut().map(|library| {
                                library.remove_track_from_playlist(playlist_id, track.id)
                            });
                            let status = match result {
                                Some(Ok(())) => {
                                    self.refresh_library_members();
                                    "Piste retirée de la playlist".to_string()
                                }
                                Some(Err(error)) => format!("Playlist : {error}"),
                                None => "Base SQLite indisponible".to_string(),
                            };
                            self.library_status = status;
                        }
                    });
                }
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Suggérer").clicked() {
                let reference = self
                    .library_selected
                    .and_then(|id| self.library_tracks.iter().find(|track| track.id == id))
                    .cloned();
                let result = match (self.library.as_ref(), reference) {
                    (Some(library), Some(track)) => Some(library.suggest_tracks(&track, 5)),
                    _ => None,
                };
                self.library_status = match result {
                    Some(Ok(suggestions)) => {
                        let names: Vec<String> = suggestions
                            .iter()
                            .map(|suggestion| suggestion.track.title.clone())
                            .collect();
                        format!("Suggestions : {}", names.join(", "))
                    }
                    Some(Err(error)) => format!("Suggestions : {error}"),
                    None => "Sélectionnez une piste de la bibliothèque".to_string(),
                };
            }
            if ui.button("Automix 5").clicked() {
                let tracks: Vec<Track> = self.library_tracks.iter().take(5).cloned().collect();
                self.library_status = match plan_automix(&tracks, TransitionMode::Fade, 4.0) {
                    Ok(plan) => format!(
                        "Automix : {} morceaux, {} transitions",
                        plan.tracks.len(),
                        plan.transitions.len()
                    ),
                    Err(error) => format!("Automix : {error}"),
                };
            }
        });

        if let Some(error) = &self.library_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.label(&self.library_status);
        ui.label(
            egui::RichText::new(YOUTUBE_MUSIC_TERMS_WARNING)
                .small()
                .weak(),
        );
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, start_requested: &mut bool) {
        let dark = ui.visuals().dark_mode;
        let rail = egui::Frame::new()
            .fill(if dark {
                theme::SURFACE
            } else {
                ui.visuals().faint_bg_color
            })
            .stroke(egui::Stroke::new(1.0, theme::line_color(ui)))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 8));
        rail.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(
                    egui::RichText::new("SEAMLESS")
                        .strong()
                        .size(21.0)
                        .extra_letter_spacing(2.5)
                        .color(theme::text_color(ui)),
                );
                let badge_fill = theme::palette_color(dark, theme::AMBRE_SIGNAL);
                let badge_text = if dark {
                    theme::ENCRE
                } else {
                    egui::Color32::WHITE
                };
                egui::Frame::new()
                    .fill(badge_fill)
                    .corner_radius(egui::CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(6, 1))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("V2")
                                .strong()
                                .size(11.0)
                                .color(badge_text),
                        );
                    });
                ui.label(
                    egui::RichText::new("Phase 4")
                        .small()
                        .color(theme::muted_color(ui)),
                );
                ui.add_space(4.0);
                let output_active = self.output.is_some();
                let output_value = if output_active {
                    format!("{} Hz", self.sample_rate)
                } else {
                    "hors ligne".to_string()
                };
                theme::status_pill(
                    ui,
                    "Sortie",
                    &output_value,
                    if output_active {
                        theme::CYAN_CUE
                    } else {
                        theme::ALERTE
                    },
                );
                theme::status_pill(ui, "Backend", self.backend.as_str(), theme::TEXTE_FAIBLE);
                theme::status_pill(
                    ui,
                    "FPS",
                    &format!("{:.0}", self.fps),
                    theme::fps_color_for(ui, self.fps),
                );
                let xruns = self.engine.xruns();
                theme::status_pill(
                    ui,
                    "Xruns",
                    &xruns.to_string(),
                    theme::xrun_color_for(ui, xruns),
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Backend").small().weak());
                let mut backends = vec![BackendKind::Default];
                backends.extend(backend::available_backends());
                let previous = self.backend;
                egui::ComboBox::from_id_salt("backend")
                    .selected_text(self.backend.as_str())
                    .show_ui(ui, |ui| {
                        for kind in backends {
                            ui.selectable_value(&mut self.backend, kind, kind.as_str());
                        }
                    });
                if previous != self.backend {
                    self.refresh_devices();
                }

                ui.label(egui::RichText::new("Master").small().weak());
                let devices = self.devices.clone();
                egui::ComboBox::from_id_salt("master-device")
                    .selected_text(
                        self.master_device
                            .clone()
                            .unwrap_or_else(|| "master défaut".to_string()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.master_device, None, "master défaut");
                        for device in &devices {
                            ui.selectable_value(
                                &mut self.master_device,
                                Some(device.clone()),
                                device,
                            );
                        }
                    });
                ui.label(egui::RichText::new("Cue").small().weak());
                egui::ComboBox::from_id_salt("cue-device")
                    .selected_text(
                        self.cue_device
                            .clone()
                            .unwrap_or_else(|| "sans cue".to_string()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.cue_device, None, "sans cue");
                        for device in &devices {
                            ui.selectable_value(&mut self.cue_device, Some(device.clone()), device);
                        }
                    });

                if theme::button_primary(ui, "Démarrer la sortie", theme::AMBRE_SIGNAL).clicked() {
                    *start_requested = true;
                }
                ui.separator();
                ui.selectable_value(
                    &mut self.view_mode,
                    ViewMode::Starter,
                    ViewMode::Starter.label(),
                );
                ui.selectable_value(&mut self.view_mode, ViewMode::Pro, ViewMode::Pro.label());
            });
        });
    }

    fn deck_panel(
        ui: &mut egui::Ui,
        index: usize,
        deck: &mut DeckUi,
        load_path: &mut String,
        engine: &EngineHandle,
        actions: &mut Vec<DeckAction>,
        sample_rate: u32,
    ) {
        let accent = theme::deck_color_for(ui, index);
        let response = theme::card_frame(ui, accent).show(ui, |ui| {
            Self::deck_content(ui, index, deck, load_path, engine, actions, sample_rate);
        });
        theme::signal_strip(ui, response.response.rect, accent);
    }

    fn deck_content(
        ui: &mut egui::Ui,
        index: usize,
        deck: &mut DeckUi,
        load_path: &mut String,
        engine: &EngineHandle,
        actions: &mut Vec<DeckAction>,
        sample_rate: u32,
    ) {
        let accent = theme::deck_color_for(ui, index);
        let playing = engine.deck_playing(index);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("DECK {}", deck_name(index)))
                    .strong()
                    .size(18.0)
                    .extra_letter_spacing(1.5)
                    .color(accent),
            );
            theme::transport_light(ui, playing, accent);
            ui.label(
                egui::RichText::new(if playing { "LECTURE" } else { "ARRÊT" })
                    .monospace()
                    .size(11.5)
                    .color(if playing {
                        accent
                    } else {
                        theme::muted_color(ui)
                    }),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let bpm_text = deck
                    .effective_bpm()
                    .map(|bpm| format!("{bpm:.2} BPM"))
                    .unwrap_or_else(|| "BPM --".to_string());
                ui.label(
                    egui::RichText::new(bpm_text)
                        .monospace()
                        .strong()
                        .size(15.0)
                        .color(theme::text_color(ui)),
                );
            });
        });
        ui.horizontal(|ui| {
            ui.text_edit_singleline(load_path);
            if theme::button_secondary(ui, "Charger").clicked() && !load_path.trim().is_empty() {
                actions.push(DeckAction::Load(index, PathBuf::from(load_path.trim())));
            }
        });
        if let Some(path) = &deck.path {
            ui.label(
                egui::RichText::new(path.display().to_string())
                    .monospace()
                    .size(11.5)
                    .color(theme::muted_color(ui)),
            );
        }

        if let Some(analysis) = &deck.analysis {
            let current_seconds = deck.control.position_frames() as f64 / sample_rate.max(1) as f64;
            let playhead = if analysis.duration_seconds > 0.0 {
                (current_seconds / analysis.duration_seconds).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            if let Some(position) = waveform::draw(ui, &analysis.waveform, playhead, accent) {
                actions.push(DeckAction::Seek(
                    index,
                    position as f64 * analysis.duration_seconds,
                ));
            }
            ui.horizontal_wrapped(|ui| {
                let key = analysis
                    .key
                    .map(|key| format!("{} {}", key.name(), key.camelot()))
                    .unwrap_or_else(|| "Tonalité --".to_string());
                ui.label(
                    egui::RichText::new(key)
                        .monospace()
                        .color(theme::muted_color(ui)),
                );
                ui.label(
                    egui::RichText::new(format!("Énergie {}", analysis.energy))
                        .monospace()
                        .color(theme::muted_color(ui)),
                );
                ui.label(
                    egui::RichText::new(format!("{:.1} s", analysis.duration_seconds))
                        .monospace()
                        .color(theme::muted_color(ui)),
                );
            });
        } else {
            ui.label("Aucune analyse disponible");
        }

        if deck.beatgrid.is_some() {
            theme::section_label(ui, "Beatgrid");
            let current_seconds = deck.control.position_frames() as f64 / sample_rate.max(1) as f64;
            let DeckUi {
                beatgrid,
                tap_times,
                ..
            } = deck;
            if let Some(grid) = beatgrid.as_mut() {
                ui.horizontal_wrapped(|ui| {
                    let mut first = grid.first_beat_seconds();
                    if ui
                        .add(
                            egui::DragValue::new(&mut first)
                                .speed(0.01)
                                .range(-60.0..=3600.0)
                                .suffix(" s"),
                        )
                        .changed()
                    {
                        grid.set_first_beat(first);
                        actions.push(DeckAction::SaveBeatgrid(index));
                    }
                    let mut bpm = grid.bpm();
                    if ui
                        .add(
                            egui::DragValue::new(&mut bpm)
                                .speed(0.1)
                                .range(30.0..=300.0)
                                .suffix(" BPM"),
                        )
                        .changed()
                    {
                        grid.set_bpm(bpm);
                        actions.push(DeckAction::SaveBeatgrid(index));
                    }
                    ui.label(format!("{} ancre(s)", grid.anchors().len()));
                });
                ui.horizontal(|ui| {
                    if ui.button("Ancre ici").clicked() {
                        let bpm = grid.bpm();
                        grid.add_anchor(current_seconds, bpm);
                        actions.push(DeckAction::SaveBeatgrid(index));
                    }
                    if ui.button("Retirer ancre").clicked() {
                        let last = grid.anchors().len().saturating_sub(1);
                        if grid.remove_anchor(last) {
                            actions.push(DeckAction::SaveBeatgrid(index));
                        }
                    }
                    if ui.button("Tap").clicked() {
                        let now = Instant::now();
                        if tap_times
                            .last()
                            .is_some_and(|last| now.duration_since(*last).as_secs_f32() > 2.0)
                        {
                            tap_times.clear();
                        }
                        if tap_times.len() >= 8 {
                            tap_times.remove(0);
                        }
                        tap_times.push(now);
                        if let Some(first) = tap_times.first() {
                            let taps: Vec<f64> = tap_times
                                .iter()
                                .map(|time| time.duration_since(*first).as_secs_f64())
                                .collect();
                            if let Some(bpm) = bpm_from_taps(&taps) {
                                grid.set_bpm(bpm);
                                actions.push(DeckAction::SaveBeatgrid(index));
                            }
                        }
                    }
                });
            }
        }

        ui.horizontal(|ui| {
            if theme::button_primary(ui, "Play", accent).clicked() {
                actions.push(DeckAction::Play(index));
            }
            if theme::button_secondary(ui, "Pause").clicked() {
                actions.push(DeckAction::Pause(index));
            }
            if theme::button_secondary(ui, "Stop").clicked() {
                actions.push(DeckAction::Stop(index));
            }
            if theme::button_secondary(ui, "Cue").clicked() {
                actions.push(DeckAction::Cue(index));
            }
        });

        ui.horizontal(|ui| {
            if ui.checkbox(&mut deck.scratch, "Scratch").changed() {
                deck.control.set_scratch(deck.scratch);
                if deck.scratch {
                    deck.control.set_scratch_offset(
                        (deck.scratch_seconds as f64 * sample_rate as f64).round() as i64,
                    );
                }
            }
            let offset_changed = ui
                .add_enabled(
                    deck.scratch,
                    egui::Slider::new(&mut deck.scratch_seconds, -3.0..=3.0)
                        .text("Offset scratch (s)"),
                )
                .changed();
            if offset_changed && deck.scratch {
                deck.control.set_scratch_offset(
                    (deck.scratch_seconds as f64 * sample_rate as f64).round() as i64,
                );
            }
            let mut slip_on = deck.slip.is_some();
            if ui.checkbox(&mut slip_on, "Slip (Flux)").changed() {
                if slip_on {
                    let origin = deck.control.position_frames();
                    deck.slip = Some(SlipClock::new(origin));
                    deck.slip_last = Instant::now();
                    deck.control.set_slip(true);
                    deck.control.set_slip_target(origin);
                } else if let Some(clock) = deck.slip.take() {
                    deck.control.set_slip(false);
                    deck.control.set_slip_target(0);
                    deck.control.request_seek(clock.target_frames());
                }
            }
        });

        let current_seconds = deck.control.position_frames() as f64 / sample_rate.max(1) as f64;
        theme::section_label(ui, "Hot cues");
        ui.horizontal_wrapped(|ui| {
            let cue_colors = [
                egui::Color32::from_rgb(92, 52, 120),
                egui::Color32::from_rgb(35, 95, 130),
                egui::Color32::from_rgb(35, 110, 82),
                egui::Color32::from_rgb(120, 100, 40),
                egui::Color32::from_rgb(125, 60, 50),
                egui::Color32::from_rgb(95, 70, 120),
                egui::Color32::from_rgb(55, 105, 115),
                egui::Color32::from_rgb(100, 85, 65),
            ];
            for (slot, color) in cue_colors.into_iter().enumerate() {
                let cue = deck.cues.get(slot).cloned();
                let text = match &cue {
                    Some(cue) => format!("{}\n{:.1} s", cue.name, cue.seconds),
                    None => format!("{}", slot + 1),
                };
                let fill = if cue.is_some() {
                    color
                } else {
                    ui.visuals().widgets.inactive.bg_fill
                };
                let text_color = if cue.is_some() {
                    egui::Color32::WHITE
                } else {
                    theme::text_color(ui)
                };
                let response = ui.add(
                    egui::Button::new(egui::RichText::new(text).color(text_color))
                        .fill(fill)
                        .min_size(egui::vec2(54.0, 34.0)),
                );
                if response.clicked() {
                    match &cue {
                        Some(cue) => actions.push(DeckAction::Seek(index, cue.seconds)),
                        None => {
                            if deck.cues.set(slot, current_seconds) {
                                actions.push(DeckAction::SaveCues(index));
                            }
                        }
                    }
                }
                if response.secondary_clicked() && cue.is_some() && deck.cues.clear(slot) {
                    actions.push(DeckAction::SaveCues(index));
                }
                response.on_hover_text("Clic : poser / aller au cue — clic droit : effacer");
            }
        });
        ui.horizontal(|ui| {
            ui.label("Nom du cue");
            egui::ComboBox::from_id_salt(("cue-edit", index))
                .selected_text(format!("{}", deck.cue_edit_slot + 1))
                .show_ui(ui, |ui| {
                    for slot in 0..HOT_CUE_SLOTS {
                        ui.selectable_value(&mut deck.cue_edit_slot, slot, format!("{}", slot + 1));
                    }
                });
            let existing_name = deck
                .cues
                .get(deck.cue_edit_slot)
                .map(|cue| cue.name.clone());
            if let Some(mut name) = existing_name {
                if ui.text_edit_singleline(&mut name).changed()
                    && deck.cues.rename(deck.cue_edit_slot, name)
                {
                    actions.push(DeckAction::SaveCues(index));
                }
            } else {
                ui.label("(vide)");
            }
        });

        if let Some(analysis) = &deck.analysis {
            let duration = analysis.duration_seconds;
            let bpm = deck.effective_bpm();
            if duration > 0.0 {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Beat Jump");
                    egui::ComboBox::from_id_salt(("beat-jump", index))
                        .selected_text(format!("{} temps", deck.beat_jump_beats))
                        .show_ui(ui, |ui| {
                            for beats in [1, 2, 4, 8, 16] {
                                ui.selectable_value(
                                    &mut deck.beat_jump_beats,
                                    beats,
                                    format!("{beats}"),
                                );
                            }
                        });
                    if let Some(bpm) = bpm {
                        if ui.button("−").clicked() {
                            if let Some(target) = beat_jump_target(
                                current_seconds,
                                bpm,
                                -deck.beat_jump_beats,
                                duration,
                            ) {
                                actions.push(DeckAction::Seek(index, target));
                            }
                        }
                        if ui.button("+").clicked() {
                            if let Some(target) = beat_jump_target(
                                current_seconds,
                                bpm,
                                deck.beat_jump_beats,
                                duration,
                            ) {
                                actions.push(DeckAction::Seek(index, target));
                            }
                        }
                    } else {
                        ui.label("(BPM manquant)");
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Loop");
                if ui.button("In").clicked() {
                    deck.loop_in = Some(current_seconds);
                    if deck.loop_out.is_some_and(|out| out <= current_seconds) {
                        deck.loop_out = None;
                    }
                }
                if ui.button("Out").clicked() {
                    if let Some(start) = deck.loop_in {
                        if current_seconds > start {
                            let start_frames = (start * sample_rate as f64) as u64;
                            let end_frames = (current_seconds * sample_rate as f64) as u64;
                            if deck.control.set_loop(start_frames, end_frames) {
                                deck.loop_out = Some(current_seconds);
                            }
                        }
                    }
                }
                egui::ComboBox::from_id_salt(("loop-beats", index))
                    .selected_text(loop_beats_label(deck.loop_beats))
                    .show_ui(ui, |ui| {
                        for beats in [
                            1.0 / 32.0,
                            1.0 / 16.0,
                            1.0 / 8.0,
                            1.0 / 4.0,
                            0.5,
                            1.0,
                            2.0,
                            4.0,
                            8.0,
                            16.0,
                            32.0,
                        ] {
                            ui.selectable_value(
                                &mut deck.loop_beats,
                                beats,
                                loop_beats_label(beats),
                            );
                        }
                    });
                if ui.button("Auto").clicked() {
                    if let Some(bpm) = bpm {
                        let beat_seconds = 60.0 / bpm as f64;
                        let end =
                            (current_seconds + deck.loop_beats as f64 * beat_seconds).min(duration);
                        if end > current_seconds {
                            let start_frames = (current_seconds * sample_rate as f64) as u64;
                            let end_frames = (end * sample_rate as f64) as u64;
                            if deck.control.set_loop(start_frames, end_frames) {
                                deck.loop_in = Some(current_seconds);
                                deck.loop_out = Some(end);
                            }
                        }
                    }
                }
                if ui.button("Loop off").clicked() {
                    deck.control.clear_loop();
                    deck.loop_in = None;
                    deck.loop_out = None;
                }
                if let (Some(start), Some(end)) = (deck.loop_in, deck.loop_out) {
                    ui.label(format!("{start:.2}–{end:.2} s"));
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Loop Roll");
                egui::ComboBox::from_id_salt(("roll-beats", index))
                    .selected_text(loop_beats_label(deck.loop_roll_beats))
                    .show_ui(ui, |ui| {
                        for beats in [1.0 / 8.0, 0.25, 0.5, 1.0, 2.0] {
                            ui.selectable_value(
                                &mut deck.loop_roll_beats,
                                beats,
                                loop_beats_label(beats),
                            );
                        }
                    });
                if deck.loop_roll.is_some() {
                    if ui.button("Relâcher").clicked() {
                        if let Some((roll, started)) = deck.loop_roll.take() {
                            let target = deck.slip.map_or_else(
                                || {
                                    roll.release_target(
                                        started.elapsed().as_secs_f64(),
                                        deck.control.current_rate(),
                                        sample_rate,
                                    )
                                },
                                |clock| clock.target_frames(),
                            );
                            deck.control.clear_loop();
                            deck.control.request_seek(target);
                        }
                    }
                } else if ui.button("Roll").clicked() {
                    if let Some(bpm) = bpm {
                        let origin = deck.control.position_frames();
                        let max_frames = (duration * sample_rate as f64) as u64;
                        if let Some(roll) =
                            LoopRoll::new(origin, bpm, deck.loop_roll_beats, sample_rate)
                                .and_then(|roll| roll.with_limit(Some(max_frames)))
                        {
                            let (start, end) = roll.range();
                            if deck.control.set_loop(start, end) {
                                deck.loop_roll = Some((roll, Instant::now()));
                            }
                        }
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Slicer");
                let mut any_down = false;
                for slice in 0..SLICER_SLICES {
                    let response = ui.add(
                        egui::Button::new(format!("{}", slice + 1))
                            .min_size(egui::vec2(30.0, 24.0)),
                    );
                    if response.is_pointer_button_down_on() {
                        any_down = true;
                        if !deck.slicer_held {
                            let previous = deck.control.loop_range();
                            let max_frames = (duration * sample_rate as f64) as u64;
                            let region = previous.or_else(|| {
                                let start = deck
                                    .control
                                    .position_frames()
                                    .min(max_frames.saturating_sub(1));
                                let length = bpm.map_or(sample_rate as u64 * 2, |bpm| {
                                    (4.0 * 60.0 / bpm as f64 * sample_rate as f64).round() as u64
                                });
                                let end = start
                                    .saturating_add(length.max(1))
                                    .min(max_frames.max(start.saturating_add(1)));
                                (end > start).then_some((start, end))
                            });
                            deck.slicer_previous_loop = previous;
                            deck.slicer_region = region;
                            deck.slicer_held = true;
                        }
                        if let Some((start, end)) = deck.slicer_region {
                            if let Some((slice_start, slice_end)) = slice_range(start, end, slice) {
                                deck.control.set_loop(slice_start, slice_end);
                            }
                        }
                    }
                }
                if !any_down && deck.slicer_held {
                    deck.slicer_held = false;
                    deck.slicer_region = None;
                    deck.control.clear_loop();
                    if let Some((start, end)) = deck.slicer_previous_loop.take() {
                        deck.control.set_loop(start, end);
                    }
                }
            });
        }

        theme::section_label(ui, "Tempo & lecture");
        if ui
            .add(egui::Slider::new(&mut deck.pitch, -12.0..=12.0).text("Pitch (demi-tons)"))
            .changed()
        {
            deck.control.set_pitch_semitones(deck.pitch);
        }
        if ui.checkbox(&mut deck.key_lock, "Key Lock").changed() {
            deck.control.set_key_lock(deck.key_lock);
        }
        if ui.checkbox(&mut deck.sync, "Sync tempo + phase").changed() {
            if !deck.sync {
                deck.control.set_sync_correction(0.0);
                deck.control.set_pitch_semitones(deck.pitch);
            }
            actions.push(DeckAction::SyncChanged);
        }
        ui.horizontal(|ui| {
            if ui
                .add(egui::Slider::new(&mut deck.brake_ms, 50..=2_000).text("Brake (ms)"))
                .changed()
            {
                deck.control.set_brake_ms(deck.brake_ms);
            }
            if ui
                .add(egui::Slider::new(&mut deck.start_ms, 50..=2_000).text("Start (ms)"))
                .changed()
            {
                deck.control.set_start_ms(deck.start_ms);
            }
        });
        let (input_latency, output_latency) = deck.control.stretch_latency();
        if input_latency > 0 || output_latency > 0 {
            let total_frames = input_latency.saturating_add(output_latency);
            let total_ms = total_frames as f32 * 1_000.0 / sample_rate.max(1) as f32;
            ui.label(
                egui::RichText::new(format!(
                    "Latence stretch ~{total_ms:.1} ms (entrée {input_latency} éch., sortie {output_latency} éch.)"
                ))
                .monospace()
                .size(11.5)
                .color(theme::muted_color(ui)),
            );
        }

        theme::section_label(ui, "EQ & filtre");
        let bands = [EqBand::Low, EqBand::Mid, EqBand::High];
        for (band_index, band) in bands.into_iter().enumerate() {
            if ui
                .add(
                    egui::Slider::new(&mut deck.eq_db[band_index], -60.0..=6.0)
                        .text(band_name(band)),
                )
                .changed()
            {
                engine.set_eq_gain_db(index, band, deck.eq_db[band_index]);
            }
        }
        if ui
            .add(egui::Slider::new(&mut deck.filter_knob, -1.0..=1.0).text("Filtre bipolaire"))
            .changed()
        {
            engine.set_filter_knob(index, deck.filter_knob);
        }
        if ui
            .add(egui::Slider::new(&mut deck.resonance, 0.0..=1.0).text("Résonance"))
            .changed()
        {
            engine.set_filter_resonance(index, deck.resonance);
        }
        theme::section_label(ui, "Effets du deck");
        for slot in 0..3 {
            ui.horizontal_wrapped(|ui| {
                let previous = deck.effect_kind[slot];
                egui::ComboBox::from_id_salt(("deck-effect-kind", index, slot))
                    .selected_text(deck.effect_kind[slot].label())
                    .show_ui(ui, |ui| {
                        for kind in EffectKind::ALL {
                            ui.selectable_value(&mut deck.effect_kind[slot], kind, kind.label());
                        }
                    });
                let mut changed = previous != deck.effect_kind[slot];
                changed |= ui
                    .add(egui::Slider::new(&mut deck.effect_amount[slot], 0.0..=1.0).text("Qté"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut deck.effect_mix[slot], 0.0..=1.0).text("Mix"))
                    .changed();
                if changed {
                    engine.set_deck_effect(
                        index,
                        slot,
                        deck.effect_kind[slot],
                        deck.effect_amount[slot],
                        deck.effect_mix[slot],
                    );
                }
            });
        }
        if let Some(error) = &deck.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn mixer_bar(&mut self, ui: &mut egui::Ui) {
        theme::card_frame(ui, theme::CYAN_CUE).show(ui, |ui| {
            theme::section_label(ui, "Mixeur");
            let meters = self.engine.meters();
            theme::vu_meter(
                ui,
                "Master",
                meters.master_rms,
                meters.master_peak,
                theme::AMBRE_SIGNAL,
            );
            theme::vu_meter(ui, "Cue", meters.cue_rms, meters.cue_peak, theme::CYAN_CUE);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let mut crossfader = self.engine.crossfader();
                if ui
                    .add(egui::Slider::new(&mut crossfader, 0.0..=1.0).text("Crossfader"))
                    .changed()
                {
                    self.engine.set_crossfader(crossfader);
                }
                let mut curve = self.engine.curve();
                egui::ComboBox::from_id_salt("curve")
                    .selected_text(curve.as_str())
                    .show_ui(ui, |ui| {
                        for option in [
                            CrossfaderCurve::Smooth,
                            CrossfaderCurve::Scratch,
                            CrossfaderCurve::Dip,
                        ] {
                            ui.selectable_value(&mut curve, option, option.as_str());
                        }
                    });
                if curve != self.engine.curve() {
                    self.engine.set_curve(curve);
                }
                let previous_master = self.sync_master;
                egui::ComboBox::from_id_salt("sync-master")
                    .selected_text(match self.sync_master {
                        1 => "Master A",
                        2 => "Master B",
                        _ => "Master auto",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.sync_master, 0, "Master auto");
                        ui.selectable_value(&mut self.sync_master, 1, "Master A");
                        ui.selectable_value(&mut self.sync_master, 2, "Master B");
                    });
                if self.sync_master != previous_master {
                    for controller in &mut self.sync_controllers {
                        controller.reset();
                    }
                    for deck in &mut self.decks {
                        deck.control.set_sync_correction(0.0);
                    }
                    self.sync_last = Instant::now();
                    if let Err(error) = self
                        .engine
                        .set_sync([self.decks[0].sync, self.decks[1].sync], self.sync_master)
                    {
                        self.status = format!("Sync : {error}");
                    }
                }
                if let Some((master, follower)) = self.engine.sync_pair() {
                    ui.label(
                        egui::RichText::new(format!(
                            "Sync : {} maître → {} suiveur",
                            deck_name(master),
                            deck_name(follower)
                        ))
                        .monospace()
                        .size(11.5)
                        .color(theme::text_color(ui)),
                    );
                } else {
                    ui.label(
                        egui::RichText::new("Sync : inactif")
                            .monospace()
                            .size(11.5)
                            .color(theme::muted_color(ui)),
                    );
                }
            });
            ui.horizontal_wrapped(|ui| {
                let mut thru = self.engine.thru();
                if ui.checkbox(&mut thru, "Thru").changed() {
                    self.engine.set_thru(thru);
                }
                let mut master = self.engine.master_volume();
                if ui
                    .add(egui::Slider::new(&mut master, 0.0..=1.0).text("Master"))
                    .changed()
                {
                    self.engine.set_master_volume(master);
                }
                let mut cue_deck = self.engine.cue_deck();
                egui::ComboBox::from_id_salt("cue-deck")
                    .selected_text(format!("Cue {}", deck_name(cue_deck)))
                    .show_ui(ui, |ui| {
                        for deck in 0..DECK_COUNT {
                            ui.selectable_value(
                                &mut cue_deck,
                                deck,
                                format!("Cue {}", deck_name(deck)),
                            );
                        }
                    });
                if cue_deck != self.engine.cue_deck() {
                    self.engine.set_cue_deck(cue_deck);
                }
                for deck in 0..DECK_COUNT {
                    let mut volume = self.engine.deck_volume(deck);
                    if ui
                        .add(
                            egui::Slider::new(&mut volume, 0.0..=2.0)
                                .text(format!("Vol {}", deck_name(deck))),
                        )
                        .changed()
                    {
                        self.engine.set_deck_volume(deck, volume);
                    }
                }
            });
            theme::section_label(ui, "Effets master");
            for slot in 0..3 {
                ui.horizontal_wrapped(|ui| {
                    let (mut kind, mut amount, mut mix) = self.engine.master_effect(slot);
                    let mut changed = false;
                    egui::ComboBox::from_id_salt(("master-effect-kind", slot))
                        .selected_text(kind.label())
                        .show_ui(ui, |ui| {
                            for option in EffectKind::ALL {
                                if ui
                                    .selectable_value(&mut kind, option, option.label())
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                    changed |= ui
                        .add(egui::Slider::new(&mut amount, 0.0..=1.0).text("Qté"))
                        .changed();
                    changed |= ui
                        .add(egui::Slider::new(&mut mix, 0.0..=1.0).text("Mix"))
                        .changed();
                    if changed {
                        self.engine.set_master_effect(slot, kind, amount, mix);
                    }
                });
            }
            ui.add_space(2.0);
            let muted = theme::muted_color(ui);
            ui.horizontal_wrapped(|ui| {
                let metric = |ui: &mut egui::Ui, text: String, color: egui::Color32| {
                    ui.label(
                        egui::RichText::new(text)
                            .monospace()
                            .size(11.5)
                            .color(color),
                    );
                };
                metric(
                    ui,
                    format!(
                        "Master peak {:.0}% · RMS {:.0}%",
                        meters.master_peak * 100.0,
                        meters.master_rms * 100.0
                    ),
                    muted,
                );
                metric(
                    ui,
                    format!(
                        "Cue peak {:.0}% · RMS {:.0}%",
                        meters.cue_peak * 100.0,
                        meters.cue_rms * 100.0
                    ),
                    muted,
                );
                metric(ui, format!("Limiteur {:.2}", meters.limiter_gain), muted);
                metric(
                    ui,
                    format!(
                        "Deck underruns {} / {}",
                        self.engine.deck_underruns(0),
                        self.engine.deck_underruns(1)
                    ),
                    muted,
                );
                metric(
                    ui,
                    format!(
                        "Cue overflow {} / underrun {}",
                        self.engine.cue_overflows(),
                        self.engine.cue_underruns()
                    ),
                    muted,
                );
                let device_errors = self.engine.device_errors();
                metric(
                    ui,
                    format!("Erreurs device {device_errors}"),
                    if device_errors == 0 {
                        muted
                    } else {
                        theme::xrun_color_for(ui, device_errors)
                    },
                );
            });
        });
    }

    fn sampler_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<DeckAction>) {
        ui.horizontal(|ui| {
            ui.label("Banque");
            for bank in 0..SAMPLER_BANKS {
                ui.selectable_value(&mut self.sampler_bank, bank, format!("{}", bank + 1));
            }
        });
        ui.horizontal(|ui| {
            for mode in PadMode::ALL {
                ui.selectable_value(&mut self.sampler_pad_mode, mode, mode.label());
            }
            ui.checkbox(&mut self.sampler_master, "Master");
            ui.checkbox(&mut self.sampler_cue, "Cue");
            ui.checkbox(&mut self.sampler_sync_bpm, "Sync BPM");
        });
        let config = PadConfig {
            mode: self.sampler_pad_mode,
            volume: 1.0,
            master: self.sampler_master,
            cue: self.sampler_cue,
            sync_bpm: self.sampler_sync_bpm,
        };
        ui.horizontal_wrapped(|ui| {
            for pad in 0..SAMPLER_PADS {
                let response = ui.button(format!("Pad {:02}", pad + 1));
                if response.clicked() {
                    actions.push(DeckAction::SamplerTrigger {
                        bank: self.sampler_bank,
                        pad,
                        config,
                    });
                }
                if response.secondary_clicked() {
                    actions.push(DeckAction::SamplerRelease {
                        bank: self.sampler_bank,
                        pad,
                    });
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Loop Recorder Deck A →");
            egui::ComboBox::from_id_salt("sampler-capture-pad")
                .selected_text(format!("Pad {}", self.sampler_capture_pad + 1))
                .show_ui(ui, |ui| {
                    for pad in 0..SAMPLER_PADS {
                        ui.selectable_value(
                            &mut self.sampler_capture_pad,
                            pad,
                            format!("Pad {}", pad + 1),
                        );
                    }
                });
            if ui.button("Capturer 2 s").clicked() {
                actions.push(DeckAction::SamplerCapture {
                    bank: self.sampler_bank,
                    pad: self.sampler_capture_pad,
                    source: CaptureSource::Deck(0),
                    seconds: 2.0,
                });
            }
            ui.label("Clic gauche : trigger · clic droit : release Gate");
        });
        ui.label(
            egui::RichText::new(
                "Routage Master/Cue, sync BPM et phase ; chargement de samples via l'API moteur. \
                 Enregistrement sans allocation dans le callback.",
            )
            .small()
            .weak(),
        );
    }

    fn stems_panel(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(
            &mut self.stems_eq,
            "Stems EQ (EQ 3 bandes + filtre par stem)",
        );
        self.stems_mixer.set_stems_eq(self.stems_eq);
        for (index, stem) in StemKind::ALL.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(stem.label());
                let mut gain = self.stems_gain[index];
                if ui
                    .add(egui::Slider::new(&mut gain, 0.0..=2.0).text("Gain"))
                    .changed()
                {
                    self.stems_gain[index] = gain;
                    self.stems_mixer.set_stem_gain(*stem, gain);
                }
                let mut filter = self.stems_filter[index];
                if ui
                    .add(egui::Slider::new(&mut filter, -1.0..=1.0).text("Filtre"))
                    .changed()
                {
                    self.stems_filter[index] = filter;
                    self.stems_mixer.set_stem_filter(*stem, filter, 0.3);
                }
            });
        }
        ui.label(
            egui::RichText::new(
                "Pipeline OLA 2 s / overlap 0,5 s et mixage 4 bus prêts. Séparateur Demucs \
                 ONNX Runtime non embarqué (modèle Git LFS/validation SNR et temps réel à faire).",
            )
            .small()
            .weak(),
        );
    }

    fn current_preferences(&self) -> UiPreferences {
        UiPreferences {
            theme: self.theme_mode,
            view_mode: self.view_mode,
            sampler_bank: self.sampler_bank,
            sampler_pad_mode: self.sampler_pad_mode,
            sampler_master: self.sampler_master,
            sampler_cue: self.sampler_cue,
            sampler_sync_bpm: self.sampler_sync_bpm,
            sampler_capture_pad: self.sampler_capture_pad,
            stems_eq: self.stems_eq,
            stems_gain: self.stems_gain,
            stems_filter: self.stems_filter,
        }
    }

    fn apply_stems_preferences(&mut self) {
        self.stems_mixer.set_stems_eq(self.stems_eq);
        for (index, stem) in StemKind::ALL.iter().enumerate() {
            self.stems_mixer
                .set_stem_gain(*stem, self.stems_gain[index]);
            self.stems_mixer
                .set_stem_filter(*stem, self.stems_filter[index], 0.3);
        }
    }

    fn sync_preferences(&mut self) {
        let snapshot = self.current_preferences();
        if snapshot == self.last_saved_preferences {
            return;
        }
        self.last_saved_preferences = snapshot.clone();
        match &self.preferences_path {
            Some(path) => match snapshot.save(path) {
                Ok(()) => self.preferences_error = None,
                Err(error) => self.preferences_error = Some(format!("préférences : {error}")),
            },
            None => {
                self.preferences_error =
                    Some("répertoire de configuration introuvable".to_string());
            }
        }
    }

    fn resolved_backup_path(&self) -> Result<PathBuf, String> {
        let trimmed = self.backup_path.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
        default_backup_path().ok_or_else(|| "répertoire de configuration introuvable".to_string())
    }

    fn report_settings(&mut self, result: Result<String, String>) {
        match result {
            Ok(message) => {
                self.settings_status = message;
                self.settings_status_is_error = false;
            }
            Err(error) => {
                self.settings_status = error;
                self.settings_status_is_error = true;
            }
        }
    }

    fn save_backup(&mut self) {
        let result = (|| -> Result<String, String> {
            let path = self.resolved_backup_path()?;
            let Some(library) = self.library.as_ref() else {
                return Err("sauvegarde impossible : bibliothèque indisponible".to_string());
            };
            let collections = library
                .export_collections()
                .map_err(|error| format!("export collections : {error}"))?;
            let Some(store) = self.mapping_store.as_ref() else {
                return Err("sauvegarde impossible : mapping indisponible".to_string());
            };
            let backup = SettingsBackup {
                preferences: self.current_preferences(),
                mapping: store.mapping().clone(),
                collections,
            };
            backup
                .write_to_path(&path)
                .map_err(|error| format!("écriture sauvegarde : {error}"))?;
            Ok(format!(
                "Sauvegarde écrite : {} ({} crate(s), {} playlist(s))",
                path.display(),
                backup.collections.crates.len(),
                backup.collections.playlists.len()
            ))
        })();
        self.report_settings(result);
    }

    fn restore_backup(&mut self, ctx: &egui::Context) {
        let result = self.apply_backup_restore(ctx);
        self.report_settings(result);
    }

    fn apply_backup_restore(&mut self, ctx: &egui::Context) -> Result<String, String> {
        let path = self.resolved_backup_path()?;
        let backup = SettingsBackup::read_from_path(&path)?;
        if self.library.is_none() {
            return Err("restauration impossible : bibliothèque indisponible".to_string());
        }
        let mapping_path = match self.mapping_store.as_ref() {
            Some(store) => store.path().to_path_buf(),
            None => default_mapping_path()
                .ok_or_else(|| "répertoire de configuration introuvable".to_string())?,
        };
        backup
            .mapping
            .save(&mapping_path)
            .map_err(|error| format!("écriture mapping : {error}"))?;
        if let Some(store) = self.mapping_store.as_mut() {
            store
                .reload()
                .map_err(|error| format!("rechargement mapping : {error}"))?;
            store.cancel_learn();
        } else {
            let store = MappingStore::load_or_default(mapping_path)
                .map_err(|error| format!("rechargement mapping : {error}"))?;
            self.mapping_store = Some(store);
        }
        let preferences = backup.preferences;
        self.theme_mode = preferences.theme;
        self.view_mode = preferences.view_mode;
        self.sampler_bank = preferences.sampler_bank;
        self.sampler_pad_mode = preferences.sampler_pad_mode;
        self.sampler_master = preferences.sampler_master;
        self.sampler_cue = preferences.sampler_cue;
        self.sampler_sync_bpm = preferences.sampler_sync_bpm;
        self.sampler_capture_pad = preferences.sampler_capture_pad;
        self.stems_eq = preferences.stems_eq;
        self.stems_gain = preferences.stems_gain;
        self.stems_filter = preferences.stems_filter;
        self.apply_stems_preferences();
        theme::apply_theme(ctx, self.theme_mode);
        if let Some(preferences_path) = self.preferences_path.clone() {
            preferences
                .save(&preferences_path)
                .map_err(|error| format!("enregistrement préférences : {error}"))?;
            self.preferences_error = None;
        } else {
            self.preferences_error = Some("répertoire de configuration introuvable".to_string());
        }
        self.last_saved_preferences = preferences;
        let report = match self.library.as_mut() {
            Some(library) => library
                .import_collections(&backup.collections, true)
                .map_err(|error| format!("import collections : {error}"))?,
            None => return Err("restauration impossible : bibliothèque indisponible".to_string()),
        };
        self.refresh_library_tracks();
        self.refresh_library_collections();
        self.library_status = format!(
            "Restauration : {} crate(s), {} playlist(s), {} membre(s), {} piste(s) ignorée(s)",
            report.crates, report.playlists, report.members, report.skipped_tracks
        );
        self.backup_replace_confirm = false;
        Ok(format!(
            "Restauration terminée depuis {} : {} crate(s), {} playlist(s), {} membre(s), {} piste(s) ignorée(s)",
            path.display(),
            report.crates,
            report.playlists,
            report.members,
            report.skipped_tracks
        ))
    }

    fn preferences_panel(&mut self, ui: &mut egui::Ui) {
        theme::section_label(ui, "Apparence");
        ui.horizontal(|ui| {
            ui.label("Thème");
            let previous = self.theme_mode;
            for mode in theme::ThemeMode::ALL {
                ui.selectable_value(&mut self.theme_mode, mode, mode.label());
            }
            if self.theme_mode != previous {
                theme::apply_theme(ui.ctx(), self.theme_mode);
            }
        });
        ui.label(
            egui::RichText::new(
                "Le thème, la vue, le sampler, les stems et le mapping sont enregistrés \
                 automatiquement dans la configuration utilisateur.",
            )
            .small()
            .weak(),
        );
        theme::section_label(ui, "Sauvegarde portable");
        ui.label(
            egui::RichText::new(
                "JSON versionné : préférences UI, mapping contrôleurs, crates, playlists et \
                 membres. Aucun secret (OAuth/YouTube, mots de passe) n'est inclus.",
            )
            .small()
            .weak(),
        );
        ui.horizontal(|ui| {
            ui.label("Chemin");
            ui.add(
                egui::TextEdit::singleline(&mut self.backup_path)
                    .id_salt("backup-path")
                    .desired_width(f32::INFINITY),
            );
        });
        ui.horizontal_wrapped(|ui| {
            if theme::button_primary(ui, "Sauvegarder", theme::AMBRE_SIGNAL).clicked() {
                self.save_backup();
            }
            if theme::button_outline(ui, "Restaurer", theme::ALERTE).clicked() {
                if self.backup_replace_confirm {
                    self.restore_backup(ui.ctx());
                } else {
                    self.report_settings(Err(
                        "Restauration refusée : cochez la confirmation de remplacement."
                            .to_string(),
                    ));
                }
            }
        });
        ui.checkbox(
            &mut self.backup_replace_confirm,
            "Je confirme le remplacement des préférences, du mapping, des crates et playlists",
        );
        if !self.settings_status.is_empty() {
            if self.settings_status_is_error {
                ui.colored_label(ui.visuals().error_fg_color, &self.settings_status);
            } else {
                ui.label(&self.settings_status);
            }
        }
        if let Some(error) = &self.preferences_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn apply_mapping_action(&mut self, action: MappingAction) {
        let outcome: Result<String, String> = match action {
            MappingAction::DeckPlay(deck) => {
                let index = deck.min(DECK_COUNT - 1);
                self.engine
                    .play(index)
                    .map(|()| format!("MIDI : Deck {} lecture", deck_name(index)))
                    .map_err(|error| error.to_string())
            }
            MappingAction::DeckPause(deck) => {
                let index = deck.min(DECK_COUNT - 1);
                self.engine
                    .pause(index)
                    .map(|()| format!("MIDI : Deck {} pause", deck_name(index)))
                    .map_err(|error| error.to_string())
            }
            MappingAction::DeckStop(deck) => {
                let index = deck.min(DECK_COUNT - 1);
                self.engine
                    .stop(index)
                    .map(|()| format!("MIDI : Deck {} stop", deck_name(index)))
                    .map_err(|error| error.to_string())
            }
            other => Ok(format!("MIDI : {other:?} (journalisé)")),
        };
        self.controller_status = match outcome {
            Ok(message) => message,
            Err(error) => format!("MIDI : erreur {error}"),
        };
    }

    fn apply_script_action(&mut self, action: ScriptAction) {
        let outcome: Result<String, String> = match action {
            ScriptAction::DeckPlay(deck) => {
                let index = deck.min(DECK_COUNT - 1);
                self.engine
                    .play(index)
                    .map(|()| format!("Lua : Deck {} lecture", deck_name(index)))
                    .map_err(|error| error.to_string())
            }
            ScriptAction::DeckPause(deck) => {
                let index = deck.min(DECK_COUNT - 1);
                self.engine
                    .pause(index)
                    .map(|()| format!("Lua : Deck {} pause", deck_name(index)))
                    .map_err(|error| error.to_string())
            }
            ScriptAction::DeckStop(deck) => {
                let index = deck.min(DECK_COUNT - 1);
                self.engine
                    .stop(index)
                    .map(|()| format!("Lua : Deck {} stop", deck_name(index)))
                    .map_err(|error| error.to_string())
            }
            other => Ok(format!("Lua : {other:?} (journalisé)")),
        };
        self.controller_status = match outcome {
            Ok(message) => message,
            Err(error) => format!("Lua : erreur {error}"),
        };
    }

    fn poll_controller_midi(&mut self) {
        let messages = self.midi.poll();
        for message in messages {
            let action = match self.mapping_store.as_mut() {
                Some(store) => match store.handle_message(&message) {
                    Ok(action) => action,
                    Err(error) => {
                        self.controller_status = format!("Mapping : {error}");
                        None
                    }
                },
                None => None,
            };
            if let Some(action) = action {
                self.apply_mapping_action(action);
            } else {
                self.controller_status = format!("MIDI : {message:?} (aucun mapping)");
            }
        }
    }

    fn push_midi_message(&mut self, message: MidiMessage) {
        if let Ok(mut inbox) = self.midi_inbox.lock() {
            inbox.push_back(message);
        }
        self.poll_controller_midi();
    }

    fn arm_controller_learn(&mut self, action: MappingAction) {
        let label = format!("{action:?}");
        match self.mapping_store.as_mut() {
            Some(store) => match store.arm_learn(action) {
                Ok(()) => {
                    self.controller_status =
                        format!("MIDI Learn armé pour {label} : envoyez un message");
                }
                Err(error) => self.controller_status = format!("MIDI Learn : {error}"),
            },
            None => self.controller_status = "Mapping indisponible".to_string(),
        }
    }

    fn run_lua_script(&mut self) {
        let Some(lua) = self.lua.as_ref() else {
            self.controller_status = "Lua : sandbox indisponible".to_string();
            return;
        };
        match lua.execute("controleur.lua", &self.lua_script) {
            Ok(()) => {
                let pending = lua.take_actions().len();
                self.controller_status = format!(
                    "Lua : script chargé (quota {} instructions, {pending} action(s) en attente)",
                    lua.instruction_limit()
                );
            }
            Err(error) => self.controller_status = format!("Lua : {error}"),
        }
    }

    fn dispatch_lua_event(&mut self, event: ScriptEvent) {
        let result = match self.lua.as_ref() {
            Some(lua) => match lua.dispatch_event(&event) {
                Ok(handled) => Ok((handled, lua.take_actions())),
                Err(error) => Err(error.to_string()),
            },
            None => Err("sandbox indisponible".to_string()),
        };
        match result {
            Ok((handled, actions)) => {
                let count = actions.len();
                for action in actions {
                    self.apply_script_action(action);
                }
                self.controller_status =
                    format!("Lua : événement traité={handled}, {count} action(s)");
            }
            Err(error) => self.controller_status = format!("Lua : {error}"),
        }
    }

    fn controllers_panel(&mut self, ui: &mut egui::Ui) {
        ui.label(&self.controller_status);
        let mapping_summary = match self.mapping_store.as_ref() {
            Some(store) => format!(
                "Mapping {} · recharges {} · Learn {:?}",
                store.path().display(),
                store.reload_count(),
                store.learn_action()
            ),
            None => "Mapping JSON indisponible".to_string(),
        };
        ui.label(egui::RichText::new(mapping_summary).small().weak());
        ui.horizontal_wrapped(|ui| {
            if ui.button("Note 11 (Play)").clicked() {
                self.push_midi_message(MidiMessage::NoteOn {
                    channel: 0,
                    note: 11,
                    velocity: 127,
                });
            }
            if ui.button("Note 12 (Pause+Stop)").clicked() {
                self.push_midi_message(MidiMessage::NoteOn {
                    channel: 0,
                    note: 12,
                    velocity: 127,
                });
            }
            if ui.button("CC 7 = 80 (Pitch)").clicked() {
                self.push_midi_message(MidiMessage::ControlChange {
                    channel: 0,
                    controller: 7,
                    value: 80,
                });
            }
            if ui.button("CC 20 = 64 (FX)").clicked() {
                self.push_midi_message(MidiMessage::ControlChange {
                    channel: 0,
                    controller: 20,
                    value: 64,
                });
            }
            if ui.button("Note 36 (Sampler)").clicked() {
                self.push_midi_message(MidiMessage::NoteOn {
                    channel: 0,
                    note: 36,
                    velocity: 127,
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Learn Deck A Play").clicked() {
                self.arm_controller_learn(MappingAction::DeckPlay(0));
            }
            if ui.button("Learn FX").clicked() {
                self.arm_controller_learn(MappingAction::FxSetParam {
                    slot: 0,
                    amount: 0.5,
                });
            }
            if ui.button("Annuler Learn").clicked() {
                if let Some(store) = self.mapping_store.as_mut() {
                    store.cancel_learn();
                }
                self.controller_status = "MIDI Learn annulé".to_string();
            }
            if ui.button("Recharger mapping").clicked() {
                match self.mapping_store.as_mut() {
                    Some(store) => match store.reload() {
                        Ok(()) => {
                            self.controller_status = format!(
                                "Mapping rechargé ({} bindings)",
                                store.mapping().bindings().len()
                            );
                        }
                        Err(error) => self.controller_status = format!("Mapping : {error}"),
                    },
                    None => self.controller_status = "Mapping indisponible".to_string(),
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("LED ON Note 11").clicked() {
                match send_led_feedback(&mut self.midi, 0, 11, true) {
                    Ok(()) => self.controller_status = "LED MIDI : Note 11 ON".to_string(),
                    Err(error) => self.controller_status = format!("LED MIDI : {error}"),
                }
            }
            if ui.button("LED OFF Note 11").clicked() {
                match send_led_feedback(&mut self.midi, 0, 11, false) {
                    Ok(()) => self.controller_status = "LED MIDI : Note 11 OFF".to_string(),
                    Err(error) => self.controller_status = format!("LED MIDI : {error}"),
                }
            }
            let sent = self
                .midi_outbox
                .lock()
                .map(|queue| queue.len())
                .unwrap_or(0);
            ui.label(format!("MIDI OUT : {sent} message(s)"));
            if ui.button("Rapport HID virtuel").clicked() {
                if let Ok(mut inbox) = self.hid_inbox.lock() {
                    inbox.push_back(vec![1, 5, 0x12, 0x34]);
                }
                let events = self.hid.poll_events();
                self.controller_status = format!("HID : {} événement(s) {events:?}", events.len());
            }
        });
        ui.separator();
        ui.label("Écrans jog (trames locales synthétiques) :");
        ui.horizontal_wrapped(|ui| {
            for vendor in JogScreenVendor::ALL {
                let screen = JogScreen::new(vendor, 0, "Titre démo", "Artiste", 120.0, 12.5, true);
                let frame = screen.encode();
                let decoded = JogScreen::decode(vendor, &frame);
                let text = decoded
                    .map(|screen| screen.display_text())
                    .unwrap_or_else(|| "trame invalide".to_string());
                ui.label(format!("{} : {text}", vendor.label()));
            }
        });
        ui.separator();
        ui.label("DVS synthétique (timecode local, carte phono réelle non testée) :");
        ui.horizontal_wrapped(|ui| {
            for format in TimecodeFormat::ALL {
                ui.selectable_value(&mut self.dvs_format, format, format.label());
            }
            ui.add(
                egui::Slider::new(&mut self.dvs_speed, 0.5..=2.0)
                    .text("Vitesse source")
                    .fixed_decimals(2),
            );
            if ui.button("Générer 1 s et décoder").clicked() {
                let sample_rate = self.sample_rate;
                let mut buffer = vec![0.0_f32; sample_rate as usize * 2];
                let mut generator = TimecodeGenerator::new(self.dvs_format, sample_rate, 0.5);
                generator.fill_interleaved(&mut buffer, self.dvs_speed, 0.0);
                let mut decoder = DvsDecoder::new(self.dvs_format, sample_rate);
                self.dvs_result = decoder.process_block(&buffer);
            }
        });
        if let Some(position) = &self.dvs_result {
            ui.label(format!(
                "DVS {} : {:.4} s · vitesse {:.3} · pitch {:+.3} · confiance {:.2}",
                position.format.label(),
                position.seconds,
                position.speed,
                position.pitch,
                position.confidence
            ));
        } else {
            ui.label("DVS : aucun verrou (générer un timecode)");
        }
        ui.separator();
        ui.label("Script Lua 5.4 sandboxé (os/io/package/debug retirés, quota d'instructions) :");
        ui.add(
            egui::TextEdit::multiline(&mut self.lua_script)
                .desired_rows(10)
                .code_editor(),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Exécuter le script").clicked() {
                self.run_lua_script();
            }
            if ui.button("Événement Note 11").clicked() {
                self.dispatch_lua_event(ScriptEvent::MidiNote {
                    channel: 0,
                    note: 11,
                    velocity: 127,
                    deck: Some(0),
                });
            }
            if ui.button("Événement CC 7 = 80").clicked() {
                self.dispatch_lua_event(ScriptEvent::MidiCc {
                    channel: 0,
                    controller: 7,
                    value: 80,
                    deck: Some(0),
                });
            }
            if ui.button("Événement Note 36").clicked() {
                self.dispatch_lua_event(ScriptEvent::MidiNote {
                    channel: 0,
                    note: 36,
                    velocity: 127,
                    deck: Some(0),
                });
            }
        });
        ui.label(
            egui::RichText::new(
                "Contrôleurs : backend virtuel mémoire DDJ-400/HID ; midir, hidapi et les \
                 périphériques réels ne sont pas activés par défaut (libudev/CI/matériel). DVS : \
                 timecode synthétique local ; protocoles propriétaires réels et carte phono non validés.",
            )
            .small()
            .weak(),
        );
    }

    fn deck_row(
        ui: &mut egui::Ui,
        indexes: [usize; 2],
        decks: &mut [DeckUi; DECK_COUNT],
        load_paths: &mut [String; DECK_COUNT],
        engine: &EngineHandle,
        actions: &mut Vec<DeckAction>,
        sample_rate: u32,
    ) {
        if ui.available_width() >= 900.0 {
            ui.columns(2, |columns| {
                for (column, index) in columns.iter_mut().zip(indexes) {
                    Self::deck_panel(
                        column,
                        index,
                        &mut decks[index],
                        &mut load_paths[index],
                        engine,
                        actions,
                        sample_rate,
                    );
                }
            });
        } else {
            for index in indexes {
                Self::deck_panel(
                    ui,
                    index,
                    &mut decks[index],
                    &mut load_paths[index],
                    engine,
                    actions,
                    sample_rate,
                );
                ui.add_space(8.0);
            }
        }
    }

    fn racks(&mut self, ui: &mut egui::Ui, actions: &mut Vec<DeckAction>) {
        theme::card_frame(ui, theme::GRILLE).show(ui, |ui| {
            theme::section_label(ui, "Racks");
            egui::CollapsingHeader::new("Sampler")
                .default_open(false)
                .show(ui, |ui| self.sampler_panel(ui, actions));
            egui::CollapsingHeader::new("Stems")
                .default_open(false)
                .show(ui, |ui| self.stems_panel(ui));
            egui::CollapsingHeader::new("Contrôleurs (MIDI/HID, Lua, DVS)")
                .default_open(false)
                .show(ui, |ui| self.controllers_panel(ui));
            egui::CollapsingHeader::new("Auto-DJ")
                .default_open(false)
                .show(ui, |ui| self.auto_dj_panel(ui));
            #[cfg(feature = "phase6")]
            {
                egui::CollapsingHeader::new("Phase 6 — Enregistrement, Diffusion, Vidéo, Karaoké")
                    .default_open(false)
                    .show(ui, |ui| {
                        let crossfader = self.engine.crossfader();
                        let phase6 = &mut self.phase6;
                        let engine = &mut self.engine;
                        if let Some(path) = phase6.panel(ui, engine, self.sample_rate, crossfader) {
                            actions.push(DeckAction::Load(0, path));
                            actions.push(DeckAction::Play(0));
                        }
                    });
            }
            egui::CollapsingHeader::new("Diagnostics")
                .default_open(false)
                .show(ui, |ui| self.diagnostics_panel(ui));
            egui::CollapsingHeader::new("Bibliothèque")
                .default_open(false)
                .show(ui, |ui| self.library_panel(ui, actions));
            egui::CollapsingHeader::new("Préférences / Sauvegarde")
                .default_open(false)
                .show(ui, |ui| self.preferences_panel(ui));
        });
    }

    fn diagnostics_panel(&mut self, ui: &mut egui::Ui) {
        let snapshot = AudioSnapshot::capture(&self.engine);
        self.diagnostics.observe(snapshot);
        let health = snapshot.error_total();
        let label_color = theme::muted_color(ui);
        let value_color = theme::text_color(ui);
        ui.horizontal_wrapped(|ui| {
            let health_color = if health == 0 {
                theme::CYAN_CUE
            } else {
                theme::xrun_color_for(ui, health)
            };
            theme::status_pill(ui, "Santé", &format!("{health} erreur(s)"), health_color);
            theme::status_pill(
                ui,
                "Xruns",
                &snapshot.xruns.to_string(),
                theme::xrun_color_for(ui, snapshot.xruns),
            );
            let playing = snapshot.playing_decks();
            theme::status_pill(
                ui,
                "Platines",
                &format!("{playing} en lecture"),
                if playing > 0 {
                    theme::AMBRE_SIGNAL
                } else {
                    theme::TEXTE_FAIBLE
                },
            );
        });
        ui.add_space(4.0);
        egui::Grid::new("diagnostics-grid")
            .num_columns(2)
            .spacing([18.0, 4.0])
            .show(ui, |ui| {
                let cue_errors = snapshot
                    .cue_overflows
                    .saturating_add(snapshot.cue_underruns);
                let cue_error_color = if cue_errors == 0 {
                    value_color
                } else {
                    theme::xrun_color_for(ui, cue_errors)
                };
                let device_error_color = if snapshot.device_errors == 0 {
                    value_color
                } else {
                    theme::xrun_color_for(ui, snapshot.device_errors)
                };
                let mut row = |label: &str, value: String, color: egui::Color32| {
                    ui.label(egui::RichText::new(label).color(label_color));
                    ui.label(egui::RichText::new(value).monospace().color(color));
                    ui.end_row();
                };
                let underruns = (0..DECK_COUNT)
                    .map(|index| format!("{} {}", deck_name(index), snapshot.deck_underruns[index]))
                    .collect::<Vec<_>>()
                    .join(" · ");
                row("Underruns decks", underruns, value_color);
                row(
                    "Cue overflow / underrun",
                    format!("{} / {}", snapshot.cue_overflows, snapshot.cue_underruns),
                    cue_error_color,
                );
                row(
                    "Erreurs device",
                    snapshot.device_errors.to_string(),
                    device_error_color,
                );
                row(
                    "Buffer",
                    format!(
                        "{} trames · {:.1} ms · {} Hz",
                        snapshot.buffer_frames,
                        snapshot.buffer_latency_ms(),
                        snapshot.sample_rate
                    ),
                    value_color,
                );
                row(
                    "Latence connue",
                    format!(
                        "{:.1} ms (limiteur {:.1} ms)",
                        snapshot.known_latency_ms(),
                        snapshot.limiter_latency_ms()
                    ),
                    value_color,
                );
                row(
                    "Slots effets actifs",
                    format!(
                        "{} deck(s) · {} master",
                        snapshot.deck_effect_slots_active, snapshot.master_effect_slots_active
                    ),
                    value_color,
                );
                row(
                    "Prises master",
                    format!(
                        "{} active(s) / {} attachée(s)",
                        snapshot.master_tap_active, snapshot.master_tap_attached
                    ),
                    value_color,
                );
                let sampler_suffix = if snapshot.sampler_recording {
                    " · Loop Recorder en cours"
                } else {
                    ""
                };
                row(
                    "Sampler",
                    format!(
                        "{} pad(s) actif(s){sampler_suffix}",
                        snapshot.sampler_active_pads
                    ),
                    value_color,
                );
                row(
                    "Journal",
                    format!("{} événement(s)", self.diagnostics.len()),
                    label_color,
                );
            });
        if let Some(event) = self.diagnostics.events().last() {
            ui.label(
                egui::RichText::new(format!(
                    "Dernier événement : {} (+{}, total {})",
                    counter_label(event.kind),
                    event.delta,
                    event.total
                ))
                .monospace()
                .size(11.5)
                .color(label_color),
            );
        }
    }

    fn footer(&self, ui: &mut egui::Ui) {
        theme::card_frame(ui, theme::GRILLE).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("STATUT")
                        .strong()
                        .size(11.0)
                        .extra_letter_spacing(1.2)
                        .color(theme::muted_color(ui)),
                );
                ui.label(
                    egui::RichText::new(&self.status)
                        .monospace()
                        .color(theme::text_color(ui)),
                );
            });
            ui.label(
                egui::RichText::new(
                    "Phase 5 : contrôleurs MIDI/HID abstraits et virtuels (DDJ-400 mémoire), mapping \
                     JSON v1 chaud, MIDI Learn, LED OUT, écrans jog Pioneer/Denon/Numark, scripts \
                     Lua 5.4 sandboxés avec quota, DVS synthétique Serato/Traktor/VirtualDJ. \
                     Backends réels (midir/hidapi), matériel, carte phono, protocoles propriétaires \
                     et mesures réelles restent à valider. Limiteur brickwall toujours dernier.",
                )
                .small()
                .weak(),
            );
            #[cfg(feature = "phase6")]
            ui.label(
                egui::RichText::new(
                    "Phase 6 : enregistrement master WAV 24-bit / MP3 320 / FLAC avec .cue, diffusion \
                     Icecast/Shoutcast HTTP, pipeline vidéo CPU (transitions synchronisées, LUT, flou, \
                     glitch, visualiseur FFT), karaoké CDG et plein écran. Décodage GPU réel, flux \
                     Icecast audible et karaoké MP3+G réel restent à valider manuellement.",
                )
                .small()
                .weak(),
            );
        });
    }
}

impl AutoDjHost for SeamlessApp {
    fn now_ms(&self) -> u64 {
        self.auto_dj_clock.elapsed().as_millis() as u64
    }

    fn observe(&self) -> PlaybackObservation {
        let mut position_frames = [0u64; 2];
        let mut audible_frames = [0u64; 2];
        let mut playing = [false; 2];
        let mut current_rate = [1.0f32; 2];
        let mut deck_volumes = [1.0f32; 2];
        let mut eq_low_db = [0.0f32; 2];
        let mut pitch_semitones = [0.0f32; 2];
        let mut sync = [false; 2];
        let mut deck_underruns = [0u64; 2];
        for index in 0..2 {
            let deck = &self.decks[index];
            position_frames[index] = deck.control.position_frames();
            audible_frames[index] = deck.control.audible_position_frames();
            playing[index] = self.engine.deck_playing(index);
            current_rate[index] = deck.control.current_rate();
            deck_volumes[index] = self.engine.deck_volume(index);
            eq_low_db[index] = self.engine.eq_gain_db(index, EqBand::Low);
            pitch_semitones[index] = deck.pitch;
            sync[index] = deck.sync;
            deck_underruns[index] = self.engine.deck_underruns(index);
        }
        let active_deck = self
            .auto_dj
            .as_ref()
            .and_then(|runtime| runtime.machine.now_playing.as_ref().map(|now| now.deck))
            .unwrap_or(0);
        PlaybackObservation {
            now_ms: self.now_ms(),
            active_deck,
            position_frames,
            audible_frames,
            playing,
            current_rate,
            xruns: self.engine.xruns(),
            deck_underruns,
            buffer_frames: 256,
            sample_rate: self.sample_rate,
            crossfader: self.engine.crossfader(),
            curve: self.engine.curve(),
            deck_volumes,
            eq_low_db,
            pitch_semitones,
            sync,
            sync_master: self.sync_master,
            output_active: self.output.is_some(),
        }
    }

    fn load_track(
        &mut self,
        deck: usize,
        _track_id: i64,
        path: &str,
        entry_seconds: f64,
        start_paused: bool,
    ) -> Result<(), String> {
        if self.output.is_none() {
            return Err("sortie audio inactive".to_string());
        }
        let path_buf = PathBuf::from(path);
        self.load_deck(deck, path_buf.clone());
        if self.decks[deck].decoder.is_none()
            || self.decks[deck].path.as_deref() != Some(path_buf.as_path())
        {
            return Err(self.decks[deck]
                .error
                .clone()
                .unwrap_or_else(|| "chargement impossible".to_string()));
        }
        self.decks[deck].control.set_braking(false);
        self.decks[deck].control.set_seek_handshake(true);
        let frames = (entry_seconds.max(0.0) * f64::from(self.sample_rate)).round() as u64;
        if frames > 0 {
            self.decks[deck].control.request_seek(frames);
        }
        if start_paused {
            self.engine.pause(deck).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn apply_command(&mut self, command: &AutoDjCommand) -> Result<(), String> {
        match command {
            AutoDjCommand::Play { deck } => {
                self.decks[*deck].control.set_braking(false);
                self.engine.play(*deck).map_err(|error| error.to_string())
            }
            AutoDjCommand::Pause { deck } => {
                self.engine.pause(*deck).map_err(|error| error.to_string())
            }
            AutoDjCommand::Stop { deck } => {
                self.decks[*deck].control.set_braking(false);
                self.engine.stop(*deck).map_err(|error| error.to_string())
            }
            AutoDjCommand::Seek { deck, frames } => {
                self.decks[*deck].control.request_seek(*frames);
                Ok(())
            }
            AutoDjCommand::SetCrossfader(value) => {
                self.engine.set_crossfader(*value);
                Ok(())
            }
            AutoDjCommand::SetCurve(curve) => {
                self.engine.set_curve(*curve);
                Ok(())
            }
            AutoDjCommand::SetDeckVolume { deck, volume } => {
                self.engine.set_deck_volume(*deck, *volume);
                Ok(())
            }
            AutoDjCommand::SetEqLowDb { deck, db } => {
                self.engine.set_eq_gain_db(*deck, EqBand::Low, *db);
                self.decks[*deck].eq_db[0] = *db;
                Ok(())
            }
            AutoDjCommand::SetPitchSemitones { deck, semitones } => {
                self.decks[*deck].pitch = *semitones;
                self.decks[*deck].control.set_pitch_semitones(*semitones);
                Ok(())
            }
            AutoDjCommand::SetSyncMode { sync, master } => {
                for (index, deck) in self.decks.iter_mut().enumerate() {
                    if index < 2 {
                        deck.sync = sync[index];
                        if !sync[index] {
                            deck.control.set_sync_correction(0.0);
                        }
                    }
                }
                self.sync_master = *master;
                self.engine
                    .set_sync(*sync, *master)
                    .map_err(|error| error.to_string())
            }
            AutoDjCommand::RestoreManual(saved) => {
                self.engine.set_crossfader(saved.crossfader);
                self.engine.set_curve(saved.curve);
                for (index, deck) in self.decks.iter_mut().enumerate().take(2) {
                    deck.pitch = saved.pitch_semitones[index];
                    deck.sync = saved.sync[index];
                    deck.eq_db[0] = saved.eq_low_db[index];
                    deck.control
                        .set_pitch_semitones(saved.pitch_semitones[index]);
                    deck.control.set_sync_correction(0.0);
                    self.engine
                        .set_deck_volume(index, saved.deck_volumes[index]);
                    self.engine
                        .set_eq_gain_db(index, EqBand::Low, saved.eq_low_db[index]);
                }
                self.sync_master = saved.sync_master;
                self.engine
                    .set_sync(saved.sync, saved.sync_master)
                    .map_err(|error| error.to_string())
            }
            AutoDjCommand::RecordHistory { track_id, deck } => {
                if let Some(library) = self.library.as_mut() {
                    let _ = library.record_history(*track_id, *deck as i64);
                }
                Ok(())
            }
            AutoDjCommand::EmergencyFade { .. } => Ok(()),
            AutoDjCommand::Load { .. }
            | AutoDjCommand::RequestSelection(_)
            | AutoDjCommand::Notify(_) => Ok(()),
        }
    }

    fn track_details(&self, deck: usize, _track_id: i64) -> Option<AutoDjDetails> {
        let deck = self.decks.get(deck)?;
        deck.decoder.as_ref()?;
        Some(AutoDjDetails {
            bpm: deck.effective_bpm(),
            beatgrid: deck.beatgrid.clone(),
            hot_cues: deck.cues.clone(),
        })
    }
}

fn auto_dj_mode_label(mode: TransitionMode) -> &'static str {
    match mode {
        TransitionMode::Fade => "Fondu",
        TransitionMode::Cut => "Coupe",
        TransitionMode::TempoMatch => "Tempo match",
    }
}

fn auto_dj_source_label(
    source: &QueueSource,
    crates: &[(i64, String)],
    playlists: &[(i64, String)],
) -> String {
    match source {
        QueueSource::Queue(ids) => format!("Bibliothèque ({} pistes)", ids.len()),
        QueueSource::Crate(id) => crates
            .iter()
            .find(|(candidate, _)| candidate == id)
            .map(|(_, name)| format!("Crate — {name}"))
            .unwrap_or_else(|| format!("Crate #{id}")),
        QueueSource::Playlist(id) => playlists
            .iter()
            .find(|(candidate, _)| candidate == id)
            .map(|(_, name)| format!("Playlist — {name}"))
            .unwrap_or_else(|| format!("Playlist #{id}")),
        QueueSource::History { limit } => format!("Historique récent ({limit})"),
    }
}

impl SeamlessApp {
    fn auto_dj_save_config(&mut self) {
        let mut error = None;
        if let Some(library) = self.library.as_mut() {
            if let Err(err) = self.auto_dj_config.save(library) {
                error = Some(err.to_string());
            }
        }
        if let Some(error) = error {
            self.auto_dj_status = format!("Auto-DJ : sauvegarde config impossible : {error}");
        }
    }

    fn auto_dj_persist(&mut self) {
        let mut error = None;
        if let Some(library) = self.library.as_mut() {
            if let Err(err) = self.auto_dj_config.save(library) {
                error = Some(err.to_string());
            }
            if let Some(runtime) = self.auto_dj.as_ref() {
                if let Err(err) = runtime.machine.queue.save(library) {
                    error = Some(err.to_string());
                }
            }
        }
        if let Some(error) = error {
            self.auto_dj_status = format!("Auto-DJ : sauvegarde impossible : {error}");
        }
    }

    fn auto_dj_send(&mut self, event: AutoDjEvent) {
        let Some(mut runtime) = self.auto_dj.take() else {
            return;
        };
        runtime.send(self, event);
        let errors = runtime.take_errors();
        if let Some(error) = errors.last() {
            self.auto_dj_status = format!("Auto-DJ : {error}");
            self.status = self.auto_dj_status.clone();
        } else if let Some(notice) = &runtime.last_notice {
            self.auto_dj_status = notice.clone();
        }
        self.auto_dj = Some(runtime);
    }

    fn auto_dj_tick(&mut self) {
        let Some(mut runtime) = self.auto_dj.take() else {
            return;
        };
        runtime.tick(self);
        let errors = runtime.take_errors();
        if let Some(error) = errors.last() {
            self.auto_dj_status = format!("Auto-DJ : {error}");
        }
        self.auto_dj = Some(runtime);
    }

    fn auto_dj_start(&mut self) {
        self.auto_dj_config.sanitize();
        let source = self.auto_dj_config.source.clone();
        let resolved = match self.library.as_ref() {
            Some(library) => {
                resolve_queue_source(library, &source).map_err(|error| error.to_string())
            }
            None => Err("base SQLite indisponible".to_string()),
        };
        match resolved {
            Ok((entries, notices)) => {
                if entries.len() < 2 {
                    self.auto_dj_status =
                        "Auto-DJ : au moins 2 pistes lisibles sont nécessaires".to_string();
                    return;
                }
                if let Some(notice) = notices.last() {
                    self.auto_dj_status = format!("Auto-DJ : {notice}");
                }
                let queue = AutoDjQueue::from_entries(source, entries);
                self.auto_dj = Some(AutoDjRuntime::new(self.auto_dj_config.clone(), queue));
                self.auto_dj_save_config();
                self.auto_dj_send(AutoDjEvent::Start);
            }
            Err(error) => {
                self.auto_dj_status = format!("Auto-DJ : {error}");
            }
        }
    }

    fn auto_dj_panel(&mut self, ui: &mut egui::Ui) {
        let snapshot: Option<AutoDjStatus> = self.auto_dj.as_ref().map(|runtime| runtime.status());
        let crates: Vec<(i64, String)> = self
            .library_crates
            .iter()
            .map(|krate| (krate.id, krate.name.clone()))
            .collect();
        let playlists: Vec<(i64, String)> = self
            .library_playlists
            .iter()
            .map(|playlist| (playlist.id, playlist.name.clone()))
            .collect();
        let library_ids: Vec<i64> = self.library_tracks.iter().map(|track| track.id).collect();

        let mut request: Option<AutoDjEvent> = None;
        let mut start_clicked = false;
        let mut stop_clicked = false;
        let mut config_changed = false;

        egui::Grid::new("auto-dj-grid")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label("Source");
                let selected =
                    auto_dj_source_label(&self.auto_dj_config.source, &crates, &playlists);
                egui::ComboBox::from_id_salt("auto-dj-source")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.auto_dj_config.source,
                            QueueSource::Queue(library_ids.clone()),
                            "Bibliothèque",
                        );
                        for (id, name) in &crates {
                            ui.selectable_value(
                                &mut self.auto_dj_config.source,
                                QueueSource::Crate(*id),
                                format!("Crate — {name}"),
                            );
                        }
                        for (id, name) in &playlists {
                            ui.selectable_value(
                                &mut self.auto_dj_config.source,
                                QueueSource::Playlist(*id),
                                format!("Playlist — {name}"),
                            );
                        }
                        ui.selectable_value(
                            &mut self.auto_dj_config.source,
                            QueueSource::History { limit: 20 },
                            "Historique récent",
                        );
                    });
                ui.end_row();

                ui.label("Sélection");
                egui::ComboBox::from_id_salt("auto-dj-selection")
                    .selected_text(match self.auto_dj_config.selection {
                        SelectionMode::Sequential => "Ordre de la file",
                        SelectionMode::Smart => "Choix automatique",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.auto_dj_config.selection,
                            SelectionMode::Sequential,
                            "Ordre de la file",
                        );
                        ui.selectable_value(
                            &mut self.auto_dj_config.selection,
                            SelectionMode::Smart,
                            "Choix automatique",
                        );
                    });
                ui.end_row();

                ui.label("Transition");
                let mut policy = match self.auto_dj_config.transition_policy {
                    TransitionPolicy::Auto => 0u8,
                    TransitionPolicy::Fixed(TransitionMode::Fade) => 1,
                    TransitionPolicy::Fixed(TransitionMode::Cut) => 2,
                    TransitionPolicy::Fixed(TransitionMode::TempoMatch) => 3,
                };
                let previous_policy = policy;
                egui::ComboBox::from_id_salt("auto-dj-policy")
                    .selected_text(match policy {
                        0 => "Auto",
                        1 => "Fondu",
                        2 => "Coupe",
                        _ => "Tempo match",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut policy, 0, "Auto");
                        ui.selectable_value(&mut policy, 1, "Fondu");
                        ui.selectable_value(&mut policy, 2, "Coupe");
                        ui.selectable_value(&mut policy, 3, "Tempo match");
                    });
                if policy != previous_policy {
                    self.auto_dj_config.transition_policy = match policy {
                        0 => TransitionPolicy::Auto,
                        1 => TransitionPolicy::Fixed(TransitionMode::Fade),
                        2 => TransitionPolicy::Fixed(TransitionMode::Cut),
                        _ => TransitionPolicy::Fixed(TransitionMode::TempoMatch),
                    };
                    config_changed = true;
                }
                ui.end_row();

                ui.label("Durée de fondu");
                if ui
                    .add(
                        egui::Slider::new(&mut self.auto_dj_config.fade_seconds, 1.0..=12.0)
                            .suffix(" s"),
                    )
                    .changed()
                {
                    config_changed = true;
                }
                ui.end_row();
            });

        if ui
            .checkbox(
                &mut self.auto_dj_config.allow_loop,
                "Boucler en fin de file",
            )
            .changed()
        {
            config_changed = true;
        }
        if ui
            .checkbox(
                &mut self.auto_dj_config.quantize_fade_to_bars,
                "Quantifier les fondus sur les mesures",
            )
            .changed()
        {
            config_changed = true;
        }

        let phase = snapshot.as_ref().map(|status| status.phase.clone());
        ui.horizontal(|ui| match phase {
            None => {
                if ui.button("Démarrer l'Auto-DJ").clicked() {
                    start_clicked = true;
                }
            }
            Some(crate::library::auto_dj::AutoDjPhase::Idle) => {
                if ui.button("Démarrer l'Auto-DJ").clicked() {
                    start_clicked = true;
                }
            }
            Some(crate::library::auto_dj::AutoDjPhase::Error) => {
                if ui.button("Réessayer").clicked() {
                    request = Some(AutoDjEvent::Retry);
                }
                if ui.button("Arrêter").clicked() {
                    request = Some(AutoDjEvent::Stop);
                    stop_clicked = true;
                }
            }
            Some(crate::library::auto_dj::AutoDjPhase::Takeover) => {
                if ui.button("Reprendre l'Auto-DJ").clicked() {
                    request = Some(AutoDjEvent::UserResume);
                }
                if ui.button("Arrêter").clicked() {
                    request = Some(AutoDjEvent::Stop);
                    stop_clicked = true;
                }
            }
            Some(crate::library::auto_dj::AutoDjPhase::Paused) => {
                if ui.button("Reprendre").clicked() {
                    request = Some(AutoDjEvent::UserResume);
                }
                if ui.button("Prendre la main").clicked() {
                    request = Some(AutoDjEvent::UserTakeover);
                }
                if ui.button("Arrêter").clicked() {
                    request = Some(AutoDjEvent::Stop);
                    stop_clicked = true;
                }
            }
            Some(_) => {
                if ui.button("Pause").clicked() {
                    request = Some(AutoDjEvent::UserPause);
                }
                if ui.button("Prendre la main").clicked() {
                    request = Some(AutoDjEvent::UserTakeover);
                }
                if ui.button("Fondu d'urgence").clicked() {
                    request = Some(AutoDjEvent::EmergencyFade);
                }
                if ui.button("Arrêter").clicked() {
                    request = Some(AutoDjEvent::Stop);
                    stop_clicked = true;
                }
            }
        });

        if !self.auto_dj_status.is_empty() {
            ui.label(egui::RichText::new(&self.auto_dj_status).small());
        }
        if let Some(status) = &snapshot {
            ui.separator();
            ui.label(format!("Phase : {}", status.phase.label()));
            if let Some(current) = &status.current {
                ui.label(format!(
                    "En cours : {} — {} (deck {}{})",
                    current.title,
                    current.artist,
                    current.deck + 1,
                    current
                        .bpm
                        .map(|bpm| format!(", {bpm:.1} BPM"))
                        .unwrap_or_default()
                ));
            }
            if let Some(next) = &status.next {
                let mut detail = format!("Suivant : {} — {}", next.title, next.artist);
                if let Some(transition) = &next.transition {
                    detail.push_str(&format!(
                        " [{} ~{:.1} s{}]",
                        auto_dj_mode_label(transition.mode),
                        transition.duration_seconds,
                        if transition.requires_sync {
                            ", sync"
                        } else {
                            ""
                        }
                    ));
                }
                ui.label(detail);
            }
            if let Some(transition) = &status.transition {
                ui.label(format!(
                    "Transition {} : {:.0} %",
                    auto_dj_mode_label(transition.mode),
                    transition.progress * 100.0
                ));
            }
            ui.label(format!(
                "File : {} piste(s), curseur {}{}",
                status.queue_len,
                status.queue_cursor,
                status
                    .ms_until_transition
                    .map(|ms| format!(", transition dans {:.1} s", ms as f64 / 1000.0))
                    .unwrap_or_default()
            ));
            if let Some(error) = &status.last_error {
                ui.colored_label(ui.visuals().error_fg_color, format!("Erreur : {error}"));
            }
            ui.label(format!(
                "Séance : {} morceaux, {} transitions, {} sauts, {} reprises, {} fondus d'urgence",
                status.stats.tracks_started,
                status.stats.transitions_completed,
                status.stats.tracks_skipped,
                status.stats.takeovers,
                status.stats.emergency_fades
            ));
            if !status.journal.is_empty() {
                ui.label("Journal Auto-DJ :");
                for notice in status.journal.iter().rev().take(5) {
                    ui.label(egui::RichText::new(format!("• {notice}")).small());
                }
            }
        }

        if config_changed {
            self.auto_dj_config.sanitize();
            self.auto_dj_save_config();
            if self.auto_dj.is_some() {
                self.auto_dj_send(AutoDjEvent::ConfigUpdated(self.auto_dj_config.clone()));
            }
        }
        if start_clicked {
            self.auto_dj_start();
        }
        if let Some(event) = request {
            self.auto_dj_send(event);
            if stop_clicked {
                self.auto_dj_persist();
            }
        }
    }
}

impl eframe::App for SeamlessApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.ctx().request_repaint();
        self.engine.drain_retired();
        self.update_analysis();
        self.poll_library_import();
        self.apply_tempo_sync();
        let sample_rate = self.sample_rate;
        for deck in &mut self.decks {
            deck.advance_slip(sample_rate);
        }
        let mut start_requested = false;
        let mut actions = Vec::new();

        egui::CentralPanel::default().show(ui, |ui| {
            self.top_bar(ui, &mut start_requested);
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .id_salt("main-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    Self::deck_row(
                        ui,
                        [0, 1],
                        &mut self.decks,
                        &mut self.load_paths,
                        &self.engine,
                        &mut actions,
                        self.sample_rate,
                    );
                    if self.view_mode == ViewMode::Pro {
                        ui.add_space(8.0);
                        Self::deck_row(
                            ui,
                            [2, 3],
                            &mut self.decks,
                            &mut self.load_paths,
                            &self.engine,
                            &mut actions,
                            self.sample_rate,
                        );
                    }
                    ui.add_space(8.0);
                    self.mixer_bar(ui);
                    ui.add_space(8.0);
                    self.racks(ui, &mut actions);
                    ui.add_space(8.0);
                    self.footer(ui);
                });
        });

        self.library_picker_window(ui.ctx());
        self.apply_actions(actions);
        if start_requested {
            self.start_audio();
        }
        self.auto_dj_tick();
        self.sync_preferences();

        self.frames += 1;
        let elapsed = self.fps_since.elapsed().as_secs_f32();
        if elapsed >= 1.0 {
            self.fps = self.frames as f32 / elapsed;
            self.frames = 0;
            self.fps_since = Instant::now();
        }

        let dropped = ui.ctx().input(|input| input.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let paths: Vec<PathBuf> = dropped
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            for path in &paths {
                if path.is_dir() {
                    continue;
                }
                let index = self
                    .decks
                    .iter()
                    .position(|deck| deck.path.is_none())
                    .unwrap_or(0);
                self.load_deck(index, path.clone());
            }
            self.start_library_import(paths);
        }
    }
}

impl Drop for SeamlessApp {
    fn drop(&mut self) {
        #[cfg(feature = "phase6")]
        self.phase6.shutdown(&mut self.engine);
        for deck in &mut self.decks {
            deck.stop();
        }
    }
}

fn deck_name(index: usize) -> &'static str {
    match index {
        0 => "A",
        1 => "B",
        2 => "C",
        _ => "D",
    }
}

fn track_label(track: &Track) -> String {
    if track.title.is_empty() {
        track.path.clone()
    } else {
        format!(
            "{} — {} · {} BPM · {}",
            track.title,
            track.artist,
            track
                .bpm
                .map_or("--".to_string(), |bpm| format!("{bpm:.1}")),
            track.musical_key.as_deref().unwrap_or("--")
        )
    }
}

fn track_field_label(field: TrackField) -> &'static str {
    match field {
        TrackField::Title => "Titre",
        TrackField::Artist => "Artiste",
        TrackField::Album => "Album",
        TrackField::Bpm => "BPM",
        TrackField::Key => "Tonalité",
        TrackField::Energy => "Énergie",
        TrackField::Duration => "Durée",
        TrackField::Added => "Ajout",
    }
}

fn band_name(band: EqBand) -> &'static str {
    match band {
        EqBand::Low => "Low",
        EqBand::Mid => "Mid",
        EqBand::High => "High",
    }
}

fn counter_label(kind: CounterKind) -> String {
    match kind {
        CounterKind::Xrun => "xrun".to_string(),
        CounterKind::DeckUnderrun(deck) => format!("underrun deck {}", deck_name(deck)),
        CounterKind::CueOverflow => "cue overflow".to_string(),
        CounterKind::CueUnderrun => "cue underrun".to_string(),
        CounterKind::DeviceError => "erreur device".to_string(),
        CounterKind::MasterTapOverflow(index) => {
            format!("débordement prise master {}", index + 1)
        }
    }
}

/// Lance l'application native.
pub(super) fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Seamless V2")
            .with_inner_size([1_200.0, 800.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Seamless",
        options,
        Box::new(|cc| Ok(Box::new(SeamlessApp::new(cc)))),
    )
}
