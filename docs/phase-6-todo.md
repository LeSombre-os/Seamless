# Todo Phase 6 — Enregistrement, Broadcast, Vidéo, Karaoké

- **Date** : 2026-12-19
- **Branche** : `V2`
- **Référence** : `docs/SPEC-V2.md` Phase 6, `docs/roadmap.md`.
- **Règle** : les validations réelles (serveur Icecast/Shoutcast, OBS, GPU,
  décodage vidéo, synchronisation visible, karaoké chanté) restent `[ ]` tant
  qu'elles ne sont pas mesurées. Les tests automatisés sont distingués.

## 1. 6.1 Enregistrement maître, encodage et `.cue` — fait localement (automatisé)

- [x] Prises master lock-free dans le moteur : `MASTER_TAP_COUNT = 2`,
  `EngineHandle::attach_master_tap`/`detach_master_tap`/`set_master_tap_active`,
  alimentation `push_master_taps` après le limiteur brickwall, producteurs retirés
  vers `retire_taps` puis libérés par `drain_retired` hors callback.
- [x] `src/audio/record.rs` : `RecordingFormat::{Wav24, Mp3, Flac}`,
  `RecordingConfig`, `RecordingSession`, `RecordError`, `CueMarker`, `CueSheet`,
  `write_cue_for_recording`.
- [x] WAV 24-bit stéréo via `hound 3.5.1` (Apache-2.0), MP3 320 kbit/s CBR via
  `chelys-mp3 0.0.4` (MIT), FLAC via `flacenc 0.5.1` (Apache-2.0) — ADR-018.
- [x] `tests/phase6.rs` : WAV 24-bit sans perte de trames (aucun drop compté) et
  `.cue` valide, FLAC décodé, MP3 décodé, index de prise invalide rejeté.
- [x] `tests/no_alloc.rs` : `engine_render_with_master_tap_does_not_allocate`.
- [ ] Validation réelle : écoute DAW des fichiers WAV 24-bit / FLAC / MP3 320 et
  absence de drop sur une session longue (MT-P6-01).
- [ ] Validation réelle de compatibilité `.cue` dans un lecteur/DAW tiers (import
  du fichier `.cue`, index et titres cohérents).
- [x] Remontée immédiate des erreurs d'ouverture : le `Sink` est créé
  synchroniquement dans `RecordingSession::start` avant le thread d'encodage
  (`recording_start_fails_immediately_on_invalid_path`).
- [x] Encodage FLAC par blocs (`FlacWriter`, blocs de 4 096 trames, en-tête
  `STREAMINFO` réécrit à l'arrêt) : mémoire bornée, plus d'accumulation RAM ;
  test de décodage exact avec bloc final court (4 101 trames).
- [x] `Drop` des sessions non finalisées désactive la prise master
  (`dropping_unfinished_sessions_disables_master_taps`).

## 2. 6.2 Diffusion Icecast/Shoutcast et capture OBS — client local fait

- [x] `src/broadcast.rs` : `BroadcastProtocol::{Icecast, Shoutcast}`,
  `BroadcastConfig`, `BroadcastSession`, en-tête HTTP `PUT`, `Authorization: Basic`
  (base64 local), en-têtes `icy-*`, encodage MP3 320 sur `TcpStream`.
- [x] Test d'intégration avec serveur Icecast mocké : flux reçu et décodé ;
  rejet HTTP 401 correctement remonté.
- [x] Documentation de la capture OBS dans `docs/manual-tests.md` (MT-P6-02).
- [ ] Validation réelle : serveur Icecast/Shoutcast effectif, flux audible dans
  VLC/navigateur/OBS, auth et métadonnées, connexion instable, drainage à l'arrêt.
- [ ] TLS non géré (HTTP en clair) ; proxy inverse ou ADR ultérieur si nécessaire.
- [x] Remontée immédiate des erreurs de connexion initiale : la connexion TCP,
  les en-têtes HTTP et l'initialisation de l'encodeur MP3 sont réalisés dans
  `BroadcastSession::start` avant le thread (`broadcast_start_fails_immediately_when_server_is_unreachable`).
- [ ] Capture OBS avec source navigateur/média réelle à exécuter et vérifier.

## 3. 6.3 Vidéo et conteneurs — pipeline CPU de référence, décodage réel `[ ]`

- [x] `src/video.rs` : `ContainerFormat`, `probe_container`, `probe_file` (MP4/MOV,
  MKV, AVI par signature/extension), `VideoFrame`, `GpuBackend`.
- [x] `TransitionKind::{Cut, Crossfade, Wipe, Glitch}` et `SyncedTransition`,
  progression pilotée par le crossfader ; `ColorLut` `.cube` trilinéaire,
  `apply_blur` boîte, `apply_glitch` déterministe, `FftVisualizer` (`rustfft`),
  `VideoPipeline`.
- [x] Tests unitaires sondage/transition/LUT/flou/glitch/FFT/pipeline et
  `tests/phase6.rs` (pipeline synchronisé).
- [x] UI `src/ui/phase6.rs` : sondage des conteneurs A/B, choix de transition,
  chargement/retrait LUT, sliders flou/glitch, case visualiseur FFT, aperçu CPU
  synthétique, bouton plein écran (`ViewportCommand::Fullscreen`).
- [x] Décodage vidéo réel via backend abstrait `VideoDecoder` et
  `FfmpegDecoder` (`ffmpeg`/`ffprobe` externes, sans shell), `VideoSync` et
  `SynchronizedVideo`, tests MP4/MKV/AVI/MOV (`tests/video_decode.rs`,
  ADR-020) ; boutons « Décoder image A/B » dans l'UI Phase 6.
- [ ] Rendu GPU réel OpenGL/Vulkan/DirectX non implémenté/validé (frames CPU
  affichées via eframe/Glow) et validation visuelle de la synchronisation
  ±1 frame sur sortie dédiée/multi-écran (MT-P6-03/04).

## 4. 6.4 Karaoké MP3+G / CD+G — parseur et rendu local faits

- [x] `src/karaoke.rs` : `KaraokeTrack`, `KaraokeFrame`, `CdgPlayer` (24 octets,
  palette 12 bits, tuiles 6×12, mémoire/bordure/défilement/transparence),
  `KaraokePlayer` (horloge 300 paquets/s depuis les trames audio, rendu 300×216).
- [x] Association MP3+G (`.mp3` + `.cdg` de même radical), tests unitaires
  tuile/timeline/taille et test d'intégration rendu.
- [x] UI : chargement karaoké, lancement sur la platine A, avancement à l'horloge
  UI et affichage de la frame.
- [ ] Validation réelle avec un vrai couple MP3+G chanté : paroles lisibles et
  synchronisées, couleurs, défilement et transparence (MT-P6-05).

## 5. Critères d'acceptation Phase 6

- [x] WAV 24-bit sans drop et `.cue` valide en test automatisé.
- [x] FLAC et MP3 320 décodables en test automatisé.
- [x] Diffusion HTTP Icecast/Shoutcast simulée par serveur mocké (flux décodé et
  rejet 401).
- [x] Pipeline vidéo/karaoké et transitions synchronisées au crossfader testés.
- [x] Rendu karaoké CD+G en mémoire 300×216.
- [x] Callback audio sans allocation avec prise master active.
- [ ] Icecast/Shoutcast réel audible (serveur et écoute réels).
- [ ] Capture OBS réelle.
- [x] Décodage vidéo MP4/MKV/AVI/MOV testé avec FFmpeg externe (`tests/video_decode.rs`).
- [ ] Backend GPU réel OpenGL/Vulkan/DirectX.
- [ ] Synchronisation vidéo/audio mesurée à ±1 frame.
- [ ] Karaoké MP3+G réel lisible à l'écran.
- [ ] Plein écran dédié multi-écran.
- [x] CI verte sur le commit poussé (run `50915001021`, 8/8 jobs verts).

Détail : `docs/ADR-018-enregistrement-broadcast.md`,
`docs/ADR-019-video-karaoke.md`, scénarios MT-P6-01 à MT-P6-05 dans
`docs/manual-tests.md`.
