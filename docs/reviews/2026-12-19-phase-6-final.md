# Revue avant push — Phase 6 finale (enregistrement, diffusion, vidéo, karaoké)

- **Date** : 2026-12-19
- **Branche** : `V2`
- **Base** : `9c3d642` (Phase 5 finale)

## Changements relus

- `Cargo.toml` / `Cargo.lock` : features `record`, `broadcast`, `video`,
  `karaoke`, `phase6` ; `app = ["audio", "ui", "controllers", "phase6"]`.
  Dépendances optionnelles : `hound 3.5.1` (Apache-2.0),
  `flacenc 0.5.1` (`default-features = false`, Apache-2.0) et
  `chelys-mp3 0.0.4` (MIT), compatibles MIT — ADR-018. `hound` reste déclaré
  en `[dev-dependencies]` pour `tests/decode.rs`, compilé sous
  `--no-default-features --features audio` par les sanitizers. Aucune
  dépendance vidéo/karaoké ajoutée (`rustfft` déjà présent).
- `src/audio/engine.rs` : prises master lock-free (`MASTER_TAP_COUNT = 2`),
  commandes `AttachMasterTap`/`DetachMasterTap`, alimentation `push_master_taps`
  après le limiteur brickwall, retrait des producteurs hors callback via
  `retire_taps`/`drain_retired`, compteurs d'overflows. `master_tap_attached`
  est mis à jour par le callback (Attach=true, Detach=false) pour acquitter le
  détachement.
- `src/audio/record.rs` : `RecordingFormat` WAV 24-bit / MP3 320 / FLAC,
  `RecordingConfig`, `RecordingSession`, `RecordError`, `Mp3Writer`, `Sink`
  (variantes WAV/MP3 boxées), encodage WAV/FLAC/MP3, `RecordingReport`,
  `CueMarker`, `CueSheet`, `CueTrack`, `cue_path_for`,
  `write_cue_for_recording`. `finish()` désactive la prise, demande le
  détachement, attend l'acquittement du callback (max 100 ms), draine le ring
  et joint le thread d'encodage.
- `src/broadcast.rs` : `BroadcastProtocol::{Icecast, Shoutcast}`,
  `BroadcastConfig`, `BroadcastError`, `BroadcastStats`, `BroadcastSession` ;
  handshake HTTP PUT (`ice-*` / `icy-*`), Basic Auth base64 local, encodage
  MP3 320 sur `TcpStream` ; `finish()` suit le même arrêt propre que
  l'enregistrement.
- `src/video.rs` : `ContainerFormat`, `probe_container`, `probe_file`
  (MP4/MOV/MKV/AVI par signature/extension, sans décodage réel), `GpuBackend`,
  `VideoFrame`, `TransitionKind`, `SyncedTransition` (transition pilotée par
  les gains du crossfader), `ColorLut` `.cube` trilinéaire, `apply_blur`,
  `apply_glitch`, `FftVisualizer` (`rustfft`), `VideoPipeline`.
- `src/karaoke.rs` : `KaraokeTrack` MP3+G/CDG, `KaraokeFrame`, `CdgPlayer`
  (paquets 24 octets, palette 12 bits, tuiles 6×12, mémoire/bordure/scroll/
  transparence, rendu 300×216), `KaraokePlayer` (`advance_to` à 300 paquets/s),
  `to_video_frame`.
- `src/ui/phase6.rs` : panneau egui « Phase 6 » (enregistrement et marqueurs
  `.cue`, diffusion Icecast/Shoutcast, sondage de conteneurs, transition, LUT,
  flou, glitch, visualiseur FFT, plein écran, chargement/lancement karaoké sur
  la platine A, aperçu CPU synthétique 320×180 via `VideoPipeline`).
- `src/ui/app.rs` / `src/ui/mod.rs` : module `phase6` sous feature, champ
  `phase6`, panneau repliable dans `App::ui`, arrêt propre dans `Drop`,
  note de bas d'écran Phase 6.
- `src/lib.rs` / `src/audio/mod.rs` : modules `record`, `broadcast`, `video`,
  `karaoke` câblés derrière leurs features.
- `tests/phase6.rs` : 7 tests d'intégration — WAV 24-bit sans drop + `.cue`
  valide, FLAC décodé, MP3 décodé, index de prise invalide rejeté, mock serveur
  Icecast + rejet HTTP 401, pipeline vidéo/karaoké synchronisé.
- `tests/no_alloc.rs` : `engine_render_with_master_tap_does_not_allocate`
  (désallocation du ring buffer déplacée hors callback via `drain_retired`).
- Docs : `docs/phase-6-todo.md`, `docs/ADR-018-enregistrement-broadcast.md`,
  `docs/ADR-019-video-karaoke.md`, `docs/manual-tests.md` (MT-P6-01 à 05),
  `docs/roadmap.md`, `README.md`, `docs/ARCHITECTURE.md`.

## Vérifications exécutées

- `cargo fmt --all -- --check` : OK.
- `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` : OK
  (0 warning/erreur).
- `cargo test --locked --all-targets` : OK — 195 tests lib + 4
  `controller_phase5` + 9 `decode` + 1 `hot_cues` + 2 `library` + 7 `no_alloc`
  + 7 `phase6` + 1 `smoke` = 226 tests, 0 échec.
- `cargo test --locked --no-default-features` : OK — 73 tests lib + 1 autre,
  0 échec.
- `cargo test --locked --no-default-features --features audio --all-targets` :
  OK — 135 tests lib + 9 `decode` + 1 `hot_cues` + 6 `no_alloc` + 1 `smoke`,
  0 échec (configuration des sanitizers).
- `cargo test --locked --doc` : OK — 0 test, 0 échec.
- `cargo build --locked --release` : OK.
- `git diff --check` : seuls avertissements CRLF Markdown attendus sur Windows.

## Règles absolues SPEC §2

1. Branche `V2` uniquement, `main` intacte
   (`341929b62850c06c00ba14b35fd810848a1fd7ec`) : respecté.
2. Aucun secret, chemin absolu codé en dur ni binaire lourd ajouté : respecté.
3. Callback audio sans allocation/désallocation/lock/log/I/O : prises master et
   retrait hors callback couverts par `tests/no_alloc.rs`.
4. Limiteur brickwall master toujours dernier : prises master alimentées après
   les limiteurs ; aucun changement du chaînage limiteur.
5. Dépendances MIT / ADR : `hound`/`flacenc` (Apache-2.0) et `chelys-mp3` (MIT)
   documentés ADR-018 ; pipeline vidéo/karaoké sans nouvelle dépendance
   (ADR-019).
6. Documentation publique (`#![deny(missing_docs)]`) : OK.
7. Tests unitaires + intégration + scénarios manuels : ajoutés.
8. UI hors callback, pas de réseau au démarrage : panneau Phase 6 hors callback ;
   diffusion uniquement sur action explicite.
9. SQLite/import hors callback : inchangé.
10. Aucune GPL imposée : inchangé.
11. `legacy/v1.2.1/` intact : inchangé.
12. CI verte avant push effectif : à vérifier après push (run local vert).

## Limites et validations réelles restant `[ ]`

- Diffusion Icecast/Shoutcast réelle audible (serveur et flux réseau requis) et
  capture OBS documentée non testées ; seule la connexion HTTP/MP3 contre un
  serveur mock est couverte. HTTP en clair sans TLS.
- Décodage vidéo réel MP4/MKV/AVI/MOV et rendu GPU OpenGL/Vulkan/DirectX non
  implémentés/validés : sondage de conteneurs et pipeline CPU de référence
  uniquement.
- Synchronisation vidéo/audio visible à ±1 frame, plein écran dédié multi-écran
  et shaders GPU réels non validés manuellement.
- Karaoké MP3+G réel (lisibilité, synchronisation avec l'audio) non validé ;
  parseur CD+G et rendu couverts par tests unitaires/intégration.
- Sessions longues : `flacenc` accumule les échantillons FLAC en mémoire
  (`shortcut:` commenté) ; encodage par blocs à prévoir pour les mix très longs.
- `RecordingSession::start` / `BroadcastSession::start` créent la ressource
  d'encodage/socket dans le thread de travail : une erreur de chemin/connexion
  initiale peut n'être remontée qu'à la fin de session. `Drop` arrête le thread
  sans désactiver explicitement la prise master (les chemins normaux passent
  par `finish()` / `Phase6Ui::shutdown()`).

## Conclusion

Implémentation Phase 6 locale cohérente et testée de bout en bout hors matériel
et hors réseau réel ; toutes les validations réelles (Icecast/Shoutcast audible,
OBS, GPU, décodage vidéo, sync visible, karaoké réel, session longue) sont
explicitement laissées `[ ]` dans `docs/phase-6-todo.md` et
`docs/manual-tests.md`. Prêt pour commit, push et vérification CI.
