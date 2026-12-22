//! Panneau egui de la Phase 6 : enregistrement, diffusion, vidéo et karaoké.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui;

use super::theme;
use crate::audio::engine::EngineHandle;
use crate::audio::record::{
    write_cue_for_recording, CueMarker, RecordingConfig, RecordingFormat, RecordingSession,
};
use crate::broadcast::{BroadcastConfig, BroadcastProtocol, BroadcastSession};
use crate::karaoke::{KaraokePlayer, KaraokeTrack};
use crate::video::{
    probe_file, ColorLut, FfmpegDecoder, TransitionKind, VideoDecoder, VideoFrame, VideoPipeline,
};

const PREVIEW_WIDTH: usize = 320;
const PREVIEW_HEIGHT: usize = 180;

pub(crate) struct Phase6Ui {
    record_format: RecordingFormat,
    record_path: String,
    record_title: String,
    cue_next_title: String,
    cue_markers: Vec<CueMarker>,
    recording: Option<RecordingSession>,
    broadcast_protocol: BroadcastProtocol,
    broadcast_host: String,
    broadcast_port: String,
    broadcast_mount: String,
    broadcast_password: String,
    broadcast_name: String,
    broadcast: Option<BroadcastSession>,
    video_path_a: String,
    video_path_b: String,
    video_status: String,
    video_transition: TransitionKind,
    video_lut_path: String,
    video_lut_loaded: bool,
    video_blur: u32,
    video_glitch: f32,
    video_visualizer: bool,
    video_fullscreen: bool,
    video_texture: Option<egui::TextureHandle>,
    video_pipeline: VideoPipeline,
    preview_a: VideoFrame,
    preview_b: VideoFrame,
    preview_audio: Vec<f32>,
    karaoke_path: String,
    karaoke: Option<(KaraokePlayer, KaraokeTrack)>,
    karaoke_started: Option<Instant>,
    karaoke_texture: Option<egui::TextureHandle>,
    status: String,
}

impl Phase6Ui {
    pub(crate) fn new() -> Self {
        let mut preview_audio = Vec::with_capacity(1024);
        for index in 0..1024 {
            let phase = 2.0 * std::f32::consts::PI * 1_000.0 * index as f32 / 48_000.0;
            preview_audio.push(phase.sin() * 0.7);
        }
        Self {
            record_format: RecordingFormat::Wav24,
            record_path: "seamless-mix.wav".to_string(),
            record_title: "Session Seamless".to_string(),
            cue_next_title: "Piste".to_string(),
            cue_markers: Vec::new(),
            recording: None,
            broadcast_protocol: BroadcastProtocol::Icecast,
            broadcast_host: "localhost".to_string(),
            broadcast_port: "8000".to_string(),
            broadcast_mount: "/stream".to_string(),
            broadcast_password: "source".to_string(),
            broadcast_name: "Seamless Live".to_string(),
            broadcast: None,
            video_path_a: String::new(),
            video_path_b: String::new(),
            video_status: "Aucun conteneur sondé".to_string(),
            video_transition: TransitionKind::Crossfade,
            video_lut_path: String::new(),
            video_lut_loaded: false,
            video_blur: 0,
            video_glitch: 0.0,
            video_visualizer: true,
            video_fullscreen: false,
            video_texture: None,
            video_pipeline: VideoPipeline::new(PREVIEW_WIDTH, PREVIEW_HEIGHT),
            preview_a: gradient_frame(PREVIEW_WIDTH, PREVIEW_HEIGHT, [180, 40, 60], [240, 170, 60]),
            preview_b: gradient_frame(PREVIEW_WIDTH, PREVIEW_HEIGHT, [30, 80, 180], [60, 200, 220]),
            preview_audio,
            karaoke_path: String::new(),
            karaoke: None,
            karaoke_started: None,
            karaoke_texture: None,
            status: "Phase 6 : enregistrement, diffusion et pipeline vidéo prêts.".to_string(),
        }
    }

    pub(crate) fn shutdown(&mut self, engine: &mut EngineHandle) {
        if let Some(session) = self.recording.take() {
            let _ = session.finish(engine);
        }
        if let Some(session) = self.broadcast.take() {
            let _ = session.finish(engine);
        }
    }

    /// Dessine le panneau ; retourne le chemin audio karaoké à charger sur la platine A.
    pub(crate) fn panel(
        &mut self,
        ui: &mut egui::Ui,
        engine: &mut EngineHandle,
        sample_rate: u32,
        crossfader: f32,
    ) -> Option<PathBuf> {
        let mut karaoke_launch = None;
        egui::CollapsingHeader::new(header_title("Enregistrement master et feuille .cue"))
            .default_open(false)
            .show(ui, |ui| {
                theme::card_frame(ui, theme::AMBRE_SIGNAL).show(ui, |ui| {
                    egui::ComboBox::from_label("Format")
                        .selected_text(self.record_format.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.record_format,
                                RecordingFormat::Wav24,
                                "WAV 24-bit",
                            );
                            ui.selectable_value(
                                &mut self.record_format,
                                RecordingFormat::Mp3,
                                "MP3 320",
                            );
                            ui.selectable_value(
                                &mut self.record_format,
                                RecordingFormat::Flac,
                                "FLAC 24-bit",
                            );
                        });
                    ui.horizontal(|ui| {
                        ui.label("Fichier");
                        ui.text_edit_singleline(&mut self.record_path);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Titre");
                        ui.text_edit_singleline(&mut self.record_title);
                    });
                    if self.recording.is_none() {
                        if theme::button_primary(
                            ui,
                            "Démarrer l'enregistrement master",
                            theme::ALERTE,
                        )
                        .clicked()
                        {
                            let config = RecordingConfig::new(
                                self.record_format,
                                PathBuf::from(self.record_path.trim()),
                                sample_rate,
                            );
                            let format_label = config.format.label();
                            match RecordingSession::start(engine, config, 0) {
                                Ok(session) => {
                                    self.cue_markers.clear();
                                    self.cue_markers.push(CueMarker {
                                        start_frames: 0,
                                        title: self.record_title.clone(),
                                        performer: "Seamless".to_string(),
                                    });
                                    self.status = format!(
                                        "Enregistrement {format_label} vers {}",
                                        session.path().display()
                                    );
                                    self.recording = Some(session);
                                }
                                Err(error) => self.status = format!("Enregistrement : {error}"),
                            }
                        }
                    } else {
                        if let Some(session) = self.recording.as_ref() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "En cours : {} trames · {} · {} dépassements",
                                    session.frames_written(),
                                    session.path().display(),
                                    session.overflows()
                                ))
                                .monospace()
                                .size(11.5)
                                .color(theme::text_color(ui)),
                            );
                        }
                        ui.horizontal(|ui| {
                            ui.label("Nouvelle piste");
                            ui.text_edit_singleline(&mut self.cue_next_title);
                            if theme::button_secondary(ui, "Marquer").clicked() {
                                if let Some(session) = self.recording.as_ref() {
                                    self.cue_markers.push(CueMarker {
                                        start_frames: session.frames_written(),
                                        title: self.cue_next_title.clone(),
                                        performer: "Seamless".to_string(),
                                    });
                                }
                            }
                        });
                        if theme::button_outline(ui, "Arrêter et écrire le .cue", theme::ALERTE)
                            .clicked()
                        {
                            if let Some(session) = self.recording.take() {
                                let title = self.record_title.clone();
                                match session.finish(engine) {
                                    Ok(report) => {
                                        let cue = write_cue_for_recording(
                                            &report.path,
                                            &title,
                                            "Seamless",
                                            &self.cue_markers,
                                            report.sample_rate,
                                        );
                                        self.status = match cue {
                                            Ok(path) => format!(
                                                "Enregistrement terminé : {} trames, {} dépassements, cue {}",
                                                report.frames,
                                                report.overflows,
                                                path.display()
                                            ),
                                            Err(error) => format!("Écriture .cue : {error}"),
                                        };
                                    }
                                    Err(error) => self.status = format!("Finalisation : {error}"),
                                }
                            }
                        }
                    }
                });
            });

        egui::CollapsingHeader::new(header_title("Diffusion Icecast / Shoutcast"))
            .default_open(false)
            .show(ui, |ui| {
                theme::card_frame(ui, theme::CYAN_CUE).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Protocole");
                        egui::ComboBox::from_id_salt("phase6-broadcast-protocol")
                            .selected_text(self.broadcast_protocol.label())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.broadcast_protocol,
                                    BroadcastProtocol::Icecast,
                                    "Icecast",
                                );
                                ui.selectable_value(
                                    &mut self.broadcast_protocol,
                                    BroadcastProtocol::Shoutcast,
                                    "Shoutcast",
                                );
                            });
                    });
                    egui::Grid::new("phase6-broadcast-grid").show(ui, |ui| {
                        ui.label("Hôte");
                        ui.text_edit_singleline(&mut self.broadcast_host);
                        ui.end_row();
                        ui.label("Port");
                        ui.text_edit_singleline(&mut self.broadcast_port);
                        ui.end_row();
                        ui.label("Montage");
                        ui.text_edit_singleline(&mut self.broadcast_mount);
                        ui.end_row();
                        ui.label("Mot de passe");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.broadcast_password).password(true),
                        );
                        ui.end_row();
                        ui.label("Nom");
                        ui.text_edit_singleline(&mut self.broadcast_name);
                        ui.end_row();
                    });
                    if self.broadcast.is_none() {
                        if theme::button_primary(
                            ui,
                            "Démarrer la diffusion MP3 320",
                            theme::AMBRE_SIGNAL,
                        )
                        .clicked()
                        {
                            match self.broadcast_port.trim().parse::<u16>() {
                                Ok(port) => {
                                    let mut config = BroadcastConfig::new(
                                        self.broadcast_protocol,
                                        self.broadcast_host.trim(),
                                        port,
                                        self.broadcast_password.clone(),
                                    );
                                    config.mount = self.broadcast_mount.trim().to_string();
                                    config.name = self.broadcast_name.clone();
                                    config.sample_rate = sample_rate;
                                    match BroadcastSession::start(engine, config, 1) {
                                        Ok(session) => {
                                            self.status = format!(
                                                "Diffusion {} active vers {}:{}",
                                                self.broadcast_protocol.label(),
                                                self.broadcast_host,
                                                port
                                            );
                                            self.broadcast = Some(session);
                                        }
                                        Err(error) => self.status = format!("Diffusion : {error}"),
                                    }
                                }
                                Err(_) => self.status = "Port de diffusion invalide".to_string(),
                            }
                        }
                    } else {
                        ui.label(
                            egui::RichText::new(format!(
                                "Diffusion active · {} dépassements",
                                self.broadcast
                                    .as_ref()
                                    .map_or(0, BroadcastSession::overflows)
                            ))
                            .monospace()
                            .size(11.5)
                            .color(theme::text_color(ui)),
                        );
                        if theme::button_outline(ui, "Arrêter la diffusion", theme::ALERTE)
                            .clicked()
                        {
                            if let Some(session) = self.broadcast.take() {
                                self.status = match session.finish(engine) {
                                    Ok(stats) => format!(
                                        "Diffusion terminée : {} trames, {} dépassements",
                                        stats.frames, stats.overflows
                                    ),
                                    Err(error) => format!("Fin de diffusion : {error}"),
                                };
                            }
                        }
                    }
                });
            });

        egui::CollapsingHeader::new(header_title(
            "Vidéo, transitions, shaders et visualiseur FFT",
        ))
        .default_open(false)
        .show(ui, |ui| {
            theme::card_frame(ui, theme::AMBRE_DESATURE).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Conteneur A");
                    ui.text_edit_singleline(&mut self.video_path_a);
                    if theme::button_secondary(ui, "Sonder A").clicked() {
                        self.video_status = probe_label(&self.video_path_a);
                    }
                    if theme::button_secondary(ui, "Décoder image A").clicked() {
                        match decode_first_frame(Path::new(self.video_path_a.trim())) {
                            Ok(frame) => {
                                self.video_status =
                                    format!("Image A décodée : {}×{}", frame.width, frame.height);
                                self.preview_a = frame;
                            }
                            Err(error) => self.video_status = format!("Décodage A : {error}"),
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Conteneur B");
                    ui.text_edit_singleline(&mut self.video_path_b);
                    if theme::button_secondary(ui, "Sonder B").clicked() {
                        self.video_status = probe_label(&self.video_path_b);
                    }
                    if theme::button_secondary(ui, "Décoder image B").clicked() {
                        match decode_first_frame(Path::new(self.video_path_b.trim())) {
                            Ok(frame) => {
                                self.video_status =
                                    format!("Image B décodée : {}×{}", frame.width, frame.height);
                                self.preview_b = frame;
                            }
                            Err(error) => self.video_status = format!("Décodage B : {error}"),
                        }
                    }
                });
                ui.label(
                    egui::RichText::new(&self.video_status)
                        .monospace()
                        .size(11.5)
                        .color(theme::muted_color(ui)),
                );
                ui.horizontal(|ui| {
                    ui.label("Transition synchronisée");
                    egui::ComboBox::from_id_salt("phase6-video-transition")
                        .selected_text(self.video_transition.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.video_transition,
                                TransitionKind::Cut,
                                "Coupe",
                            );
                            ui.selectable_value(
                                &mut self.video_transition,
                                TransitionKind::Crossfade,
                                "Fondu",
                            );
                            ui.selectable_value(
                                &mut self.video_transition,
                                TransitionKind::Wipe,
                                "Balayage",
                            );
                            ui.selectable_value(
                                &mut self.video_transition,
                                TransitionKind::Glitch,
                                "Glitch",
                            );
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("LUT .cube");
                    ui.text_edit_singleline(&mut self.video_lut_path);
                });
                if theme::button_secondary(ui, "Charger la LUT").clicked() {
                    match ColorLut::from_file(Path::new(self.video_lut_path.trim())) {
                        Ok(lut) => {
                            self.video_pipeline.set_lut(Some(lut));
                            self.video_lut_loaded = true;
                            self.video_status = "LUT 3D chargée".to_string();
                        }
                        Err(error) => self.video_status = format!("LUT : {error}"),
                    }
                }
                if self.video_lut_loaded && theme::button_secondary(ui, "Retirer la LUT").clicked()
                {
                    self.video_pipeline.set_lut(None);
                    self.video_lut_loaded = false;
                    self.video_status = "LUT retirée".to_string();
                }
                ui.add(egui::Slider::new(&mut self.video_blur, 0..=8).text("Flou (rayon)"));
                ui.add(egui::Slider::new(&mut self.video_glitch, 0.0..=1.0).text("Glitch"));
                ui.checkbox(&mut self.video_visualizer, "Visualiseur FFT → shader");
                let fullscreen_label = if self.video_fullscreen {
                    "Quitter le plein écran"
                } else {
                    "Plein écran"
                };
                if theme::button_secondary(ui, fullscreen_label).clicked() {
                    self.video_fullscreen = !self.video_fullscreen;
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                            self.video_fullscreen,
                        ));
                }
                self.video_pipeline.set_transition(self.video_transition);
                self.video_pipeline.set_blur(self.video_blur);
                self.video_pipeline.set_glitch(self.video_glitch);
                self.video_pipeline
                    .set_visualizer_enabled(self.video_visualizer);
                let time = ui.input(|input| input.time) as f32;
                for (index, sample) in self.preview_audio.iter_mut().enumerate() {
                    let base = 2.0 * std::f32::consts::PI * 1_000.0 * index as f32 / 48_000.0;
                    let wobble = 2.0 * std::f32::consts::PI * 3_000.0 * index as f32 / 48_000.0;
                    *sample = (base + time * 0.7).sin() * 0.55
                        + (wobble).sin() * (0.25 + 0.2 * time.sin());
                }
                let frame = self
                    .video_pipeline
                    .compose(
                        &self.preview_a,
                        &self.preview_b,
                        crossfader,
                        &self.preview_audio,
                    )
                    .clone();
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [frame.width, frame.height],
                    &frame.rgba,
                );
                match &mut self.video_texture {
                    Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        self.video_texture = Some(ui.ctx().load_texture(
                            "phase6-video-preview",
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                show_texture(ui, &self.video_texture, 480.0);
                ui.label(
                    egui::RichText::new(
                        "Aperçu CPU synthétique (transitions, LUT, flou, glitch, FFT). \
                         Décodage GPU réel OpenGL/Vulkan/DirectX et sortie dédiée à valider.",
                    )
                    .small()
                    .weak(),
                );
            });
        });

        egui::CollapsingHeader::new(header_title("Karaoké MP3+G / CDG"))
            .default_open(false)
            .show(ui, |ui| {
                theme::card_frame(ui, theme::CYAN_DESATURE).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Fichier MP3 ou CDG");
                        ui.text_edit_singleline(&mut self.karaoke_path);
                        if theme::button_secondary(ui, "Charger").clicked() {
                            let path = PathBuf::from(self.karaoke_path.trim());
                            match KaraokeTrack::from_path(&path).and_then(|track| {
                                KaraokePlayer::from_track(&track).map(|player| (player, track))
                            }) {
                                Ok((player, track)) => {
                                    self.status = format!(
                                        "Karaoké chargé : {} paquets CDG, audio {}",
                                        player.packet_count(),
                                        track.audio_path.display()
                                    );
                                    self.karaoke = Some((player, track));
                                    self.karaoke_started = None;
                                    self.karaoke_texture = None;
                                }
                                Err(error) => self.status = format!("Karaoké : {error}"),
                            }
                        }
                    });
                    if let Some((player, track)) = self.karaoke.as_ref() {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} paquets · audio {}",
                                player.packet_count(),
                                track.audio_path.display()
                            ))
                            .monospace()
                            .size(11.5)
                            .color(theme::text_color(ui)),
                        );
                    }
                    if self.karaoke.is_some() {
                        ui.horizontal(|ui| {
                            if theme::button_primary(ui, "Lancer sur la platine A", theme::CYAN_CUE)
                                .clicked()
                            {
                                self.karaoke_started = Some(Instant::now());
                                karaoke_launch = self
                                    .karaoke
                                    .as_ref()
                                    .map(|(_, track)| track.audio_path.clone());
                            }
                            if theme::button_outline(ui, "Arrêter la platine A", theme::ALERTE)
                                .clicked()
                            {
                                self.karaoke_started = None;
                                let _ = engine.stop(0);
                            }
                        });
                        if let Some((player, _)) = self.karaoke.as_mut() {
                            let frames = self
                                .karaoke_started
                                .map(|start| {
                                    start.elapsed().as_secs_f64() * f64::from(sample_rate.max(1))
                                })
                                .unwrap_or(0.0) as u64;
                            player.advance_to(frames, sample_rate);
                            let frame = player.render();
                            let image = egui::ColorImage::from_rgba_unmultiplied(
                                [frame.width, frame.height],
                                &frame.rgba,
                            );
                            match &mut self.karaoke_texture {
                                Some(texture) => texture.set(image, egui::TextureOptions::NEAREST),
                                None => {
                                    self.karaoke_texture = Some(ui.ctx().load_texture(
                                        "phase6-karaoke",
                                        image,
                                        egui::TextureOptions::NEAREST,
                                    ));
                                }
                            }
                        }
                        show_texture(ui, &self.karaoke_texture, 300.0);
                    }
                });
            });

        ui.label(egui::RichText::new(&self.status).small().weak());
        karaoke_launch
    }
}

fn header_title(text: &str) -> egui::RichText {
    egui::RichText::new(text)
        .strong()
        .size(13.0)
        .extra_letter_spacing(0.8)
}

fn decode_first_frame(path: &Path) -> Result<VideoFrame, String> {
    if path.as_os_str().is_empty() {
        return Err("chemin vide".to_string());
    }
    let mut decoder = FfmpegDecoder::open(path).map_err(|error| error.to_string())?;
    let result = match decoder.next_frame() {
        Ok(Some(frame)) => Ok(frame),
        Ok(None) => Err("aucune image vidéo dans le fichier".to_string()),
        Err(error) => Err(error.to_string()),
    };
    decoder.close();
    result
}

fn gradient_frame(width: usize, height: usize, left: [u8; 3], right: [u8; 3]) -> VideoFrame {
    let mut frame = VideoFrame::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let mix_x = if width > 1 {
                x as f32 / (width - 1) as f32
            } else {
                0.0
            };
            let mix_y = if height > 1 {
                y as f32 / (height - 1) as f32
            } else {
                0.0
            };
            let mix = (mix_x * 0.7 + mix_y * 0.3).clamp(0.0, 1.0);
            let channel = |index: usize| {
                (f32::from(left[index]) * (1.0 - mix) + f32::from(right[index]) * mix).round() as u8
            };
            frame.set_pixel(x, y, [channel(0), channel(1), channel(2), 255]);
        }
    }
    frame
}

fn probe_label(path_text: &str) -> String {
    let path = Path::new(path_text.trim());
    if path.as_os_str().is_empty() {
        return "Chemin de conteneur vide".to_string();
    }
    match probe_file(path) {
        Ok(Some(format)) => format!("Conteneur {} détecté", format.label()),
        Ok(None) => "Conteneur inconnu (MP4/MOV/MKV/AVI attendus)".to_string(),
        Err(error) => format!("Sondage impossible : {error}"),
    }
}

fn show_texture(ui: &mut egui::Ui, texture: &Option<egui::TextureHandle>, max_width: f32) {
    let Some(texture) = texture else {
        return;
    };
    let size = texture.resolution();
    if size[0] == 0 || size[1] == 0 {
        return;
    }
    let width = ui.available_width().clamp(32.0, max_width);
    let height = width * size[1] as f32 / size[0] as f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    ui.painter().image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}
