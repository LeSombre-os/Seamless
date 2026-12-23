//! Tests d'intégration du mode Auto-DJ : persistance SQLite, résolution des
//! sources de file, sélection Smart et planification sur des pistes réelles.

#![cfg(feature = "library")]
#![allow(clippy::field_reassign_with_default)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use seamless::analysis::BeatGrid;
use seamless::deck::HotCueBank;
use seamless::library::auto_dj::{
    plan_transition, resolve_queue_source, select_next, AutoDjCommand, AutoDjConfig, AutoDjEvent,
    AutoDjMachine, AutoDjPhase, AutoDjQueue, QueueSource, SelectionMode, SelectionPurpose,
    SelectionRequest, TrackInfo, TransitionPolicy,
};
use seamless::library::automix::TransitionMode;
use seamless::library::{Library, PlaylistKind};

fn unique_suffix(label: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("seamless-auto-dj-{label}-{}-{nanos}", std::process::id())
}

fn temp_database_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{}.db", unique_suffix(label)))
}

fn temp_import_directory(label: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(unique_suffix(label));
    fs::create_dir_all(&directory).expect("dossier temporaire");
    directory
}

fn write_wav(path: &Path, seed: i16) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("création WAV");
    for index in 0..4_410_i16 {
        writer
            .write_sample(seed.saturating_add(index % 7))
            .expect("échantillon");
    }
    writer.finalize().expect("finalisation WAV");
}

fn import_tracks(library: &mut Library, count: usize) -> (Vec<i64>, PathBuf) {
    let directory = temp_import_directory("import");
    let mut paths = Vec::with_capacity(count);
    for index in 0..count {
        let path = directory.join(format!("Artiste - Piste {index}.wav"));
        write_wav(&path, (index as i16 + 1) * 100);
        paths.push(path);
    }
    let report = library.import_files(&paths).expect("import");
    assert_eq!(
        report.imported, count,
        "toutes les pistes doivent être importées"
    );
    let mut ids: Vec<i64> = library
        .list_tracks()
        .expect("liste")
        .into_iter()
        .map(|track| track.id)
        .collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), count);
    (ids, directory)
}

#[test]
fn config_queue_and_sources_persist_through_sqlite() {
    let database = temp_database_path("persistence");
    let (imported, import_directory) = {
        let mut library = Library::open(&database).expect("ouverture base");
        let (ids, import_directory) = import_tracks(&mut library, 4);
        library
            .update_track_analysis(ids[0], Some(124.0), Some("8A"), Some(50))
            .expect("analyse 0");
        library
            .update_track_analysis(ids[1], Some(128.0), Some("9A"), Some(65))
            .expect("analyse 1");
        library
            .update_track_analysis(ids[2], Some(132.0), Some("10A"), Some(80))
            .expect("analyse 2");

        let crate_id = library.create_crate("Set Auto-DJ").expect("création crate");
        for id in &ids[..3] {
            library
                .add_track_to_crate(crate_id, *id)
                .expect("ajout crate");
        }
        let playlist_id = library
            .create_playlist("Chill", PlaylistKind::Manual, None)
            .expect("création playlist");
        library
            .add_track_to_playlist(playlist_id, ids[1])
            .expect("ajout playlist 1");
        library
            .add_track_to_playlist(playlist_id, ids[3])
            .expect("ajout playlist 2");
        library.record_history(ids[1], 0).expect("historique 1");
        library.record_history(ids[0], 1).expect("historique 0");

        let mut config = AutoDjConfig::default();
        config.source = QueueSource::Crate(crate_id);
        config.selection = SelectionMode::Smart;
        config.transition_policy = TransitionPolicy::Fixed(TransitionMode::Fade);
        config.fade_seconds = 4.5;
        config.allow_loop = true;
        config.max_track_seconds = Some(300.0);
        config.save(&mut library).expect("sauvegarde config");

        let (entries, notices) = resolve_queue_source(&library, &QueueSource::Crate(crate_id))
            .expect("résolution crate");
        assert!(notices.is_empty());
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.track_id)
                .collect::<Vec<_>>(),
            ids[..3].to_vec()
        );
        let (playlist_entries, _) =
            resolve_queue_source(&library, &QueueSource::Playlist(playlist_id))
                .expect("résolution playlist");
        assert_eq!(
            playlist_entries
                .iter()
                .map(|entry| entry.track_id)
                .collect::<Vec<_>>(),
            vec![ids[1], ids[3]]
        );
        let (history_entries, _) =
            resolve_queue_source(&library, &QueueSource::History { limit: 10 })
                .expect("résolution historique");
        let mut history_ids: Vec<i64> =
            history_entries.iter().map(|entry| entry.track_id).collect();
        history_ids.sort_unstable();
        let mut expected_history = vec![ids[0], ids[1]];
        expected_history.sort_unstable();
        assert_eq!(history_ids, expected_history);
        let (partial, notices) =
            resolve_queue_source(&library, &QueueSource::Queue(vec![ids[2], 9_999_999]))
                .expect("résolution file");
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].track_id, ids[2]);
        assert!(!notices.is_empty(), "identifiant inconnu signalé");

        let mut queue = AutoDjQueue::from_entries(QueueSource::Crate(crate_id), entries);
        queue.cursor = 1;
        queue.save(&mut library).expect("sauvegarde file");
        ((ids, crate_id, config, queue), import_directory)
    };

    {
        let mut library = Library::open(&database).expect("réouverture base");
        let (_ids, crate_id, expected_config, expected_queue) = imported;
        let _keep_import_directory = &import_directory;
        let config = AutoDjConfig::load(&library)
            .expect("lecture config")
            .expect("config présente");
        assert_eq!(config, expected_config);
        let queue = AutoDjQueue::load(&library)
            .expect("lecture file")
            .expect("file présente");
        assert_eq!(queue, expected_queue);
        assert_eq!(queue.source, QueueSource::Crate(crate_id));
        assert_eq!(queue.cursor, 1);

        let mut updated = config;
        updated.fade_seconds = 2.0;
        updated.allow_loop = false;
        updated.save(&mut library).expect("mise à jour config");
        let reloaded = AutoDjConfig::load(&library)
            .expect("relecture config")
            .expect("config mise à jour");
        assert_eq!(reloaded, updated);
    }
    let _ = fs::remove_dir_all(&import_directory);
    let _ = fs::remove_file(&database);
}

#[test]
fn smart_selection_and_transition_planning_use_library_metadata() {
    let database = temp_database_path("planning");
    let mut library = Library::open(&database).expect("ouverture base");
    let (ids, import_directory) = import_tracks(&mut library, 3);
    library
        .update_track_analysis(ids[0], Some(120.0), Some("8A"), Some(50))
        .expect("analyse 0");
    library
        .update_track_analysis(ids[1], Some(122.0), Some("9A"), Some(55))
        .expect("analyse 1");
    library
        .update_track_analysis(ids[2], Some(170.0), Some("12B"), Some(90))
        .expect("analyse 2");

    let (entries, _) =
        resolve_queue_source(&library, &QueueSource::Queue(ids.clone())).expect("résolution file");
    assert_eq!(entries.len(), 3);
    let mut config = AutoDjConfig::default();
    config.selection = SelectionMode::Smart;
    config.transition_policy = TransitionPolicy::Fixed(TransitionMode::Fade);
    config.fade_seconds = 3.5;
    config.quantize_fade_to_bars = false;
    config.bass_swap = false;

    let queue = AutoDjQueue::from_entries(QueueSource::Queue(ids.clone()), entries.clone());
    let request = SelectionRequest {
        request_id: 42,
        config: config.clone(),
        queue: queue.clone(),
        current_track_id: Some(ids[0]),
        session_played: vec![ids[0]],
        history: Vec::new(),
        unavailable: Vec::new(),
        now_ms: 0,
        purpose: SelectionPurpose::Next,
    };
    let selection = select_next(&request).expect("sélection Smart");
    assert_ne!(selection.track.id, ids[0]);
    assert!(selection.track.id == ids[1] || selection.track.id == ids[2]);
    assert!(selection.score.is_finite());
    assert_eq!(selection.request_id, 42);

    let from = &entries[0];
    let to = &entries[1];
    let from_info = TrackInfo {
        bpm: from.bpm,
        beatgrid: BeatGrid::new(0.0, from.bpm.unwrap_or(120.0)),
        hot_cues: HotCueBank::new(),
        duration_seconds: from.duration_seconds,
    };
    let to_info = TrackInfo {
        bpm: to.bpm,
        beatgrid: BeatGrid::new(0.0, to.bpm.unwrap_or(120.0)),
        hot_cues: HotCueBank::new(),
        duration_seconds: to.duration_seconds,
    };
    let plan = plan_transition(&config, from, &from_info, to, &to_info, 0.0);
    assert_eq!(plan.mode, TransitionMode::Fade);
    assert_eq!(plan.from_track_id, ids[0]);
    assert_eq!(plan.to_track_id, ids[1]);
    assert!((plan.duration_seconds - 3.5).abs() < 1e-6);

    let mut machine = AutoDjMachine::new(config, queue);
    let commands = machine.step(AutoDjEvent::Start, 0);
    assert_eq!(machine.phase, AutoDjPhase::Preparing);
    assert!(matches!(
        commands.as_slice(),
        [AutoDjCommand::Load { track_id, .. }, AutoDjCommand::Notify(_)]
            if *track_id == ids[0]
    ));

    let _ = fs::remove_dir_all(&import_directory);
    let _ = fs::remove_file(&database);
}

#[test]
fn invalid_persisted_config_falls_back_cleanly() {
    let database = temp_database_path("corrupt");
    let mut library = Library::open(&database).expect("ouverture base");
    library
        .set_setting("auto_dj.config.v1", "{not-json")
        .expect("écriture corrompue");
    assert_eq!(
        AutoDjConfig::load(&library).expect("lecture tolérante"),
        Some(AutoDjConfig::default())
    );
    library
        .set_setting("auto_dj.queue.v1", "[]")
        .expect("file corrompue");
    assert_eq!(
        AutoDjQueue::load(&library).expect("lecture tolérante file"),
        None
    );
    let _ = fs::remove_file(&database);
}
