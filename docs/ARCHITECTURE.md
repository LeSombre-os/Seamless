# Architecture cible — Seamless V2

## Vue d'ensemble

Seamless V2 est une application desktop native en Rust, local-first, organisée autour d'un moteur audio temps réel strict. L'interface, la bibliothèque, l'analyse, les stems IA, le réseau et la vidéo vivent hors du thread audio.

```
┌─────────────────────────────────────────────────────────────┐
│ UI (egui/Glow) — ≥ 60 FPS                                     │
│  vues Starter / Essentials / Pro / Performance / Video      │
└───────────────┬─────────────────────────────────────────────┘
                │ commandes + ring buffers lock-free
┌───────────────▼─────────────────────────────────────────────┐
│ Core (états, commandes, événements)                          │
├──────────────┬──────────────┬───────────────┬───────────────┤
│ Deck A/B/C/D │ Mixer/DSP    │ Sampler       │ Stems IA      │
│ lecture,     │ EQ, filtre,  │ 16 pads       │ Demucs ONNX   │
│ pitch, sync  │ crossfader,  │ Loop recorder │ 4 bus         │
│ hot cues     │ limiteur     │               │               │
└──────┬───────┴──────┬───────┴───────┬───────┴───────┬───────┘
       │              │               │               │
┌──────▼──────┐ ┌─────▼──────┐ ┌──────▼──────┐ ┌──────▼──────┐
│ Audio I/O   │ │ Analyse    │ │ Bibliothèque│ │ Streaming   │
│ cpal        │ │ BPM, key,  │ │ SQLite      │ │ YT Music    │
│ Master+Cue  │ │ beatgrid,  │ │ crates,     │ │ OAuth,      │
│ ASIO/Core/  │ │ énergie    │ │ playlists   │ │ yt-dlp      │
│ ALSA/JACK   │ │            │ │             │ │             │
└─────────────┘ └────────────┘ └─────────────┘ └─────────────┘
┌─────────────┐ ┌────────────┐ ┌─────────────┐ ┌─────────────┐
│ Contrôleurs │ │ DVS        │ │ Vidéo       │ │ Broadcast   │
│ MIDI/HID/Lua│ │ timecode   │ │ OpenGL/     │ │ Icecast/    │
│             │ │            │ │ Vulkan/DX   │ │ Shoutcast   │
└─────────────┘ └────────────┘ └─────────────┘ └─────────────┘
```

## Règles temps réel

1. **Thread audio = temps réel strict.** Aucune allocation, aucun lock bloquant, aucun log, aucune I/O, aucun appel système.
2. **Ring buffers lock-free** entre UI/décodeurs et callback audio.
3. **Deux devices simultanés** : `MasterDevice` et `CueDevice` indépendants.
4. **Limiteur brickwall master** toujours actif : ceiling `-0.3 dBFS`, look-ahead ≥ `1.5 ms`.
5. **Décodage en amont** : thread dédié → ring buffer → callback. Jamais de décodage dans le callback.
6. **Xruns** comptés atomiquement et exposés à l'UI ; aucun log dans le callback.
7. **Analyse, DB, IA, réseau** dans des threads dédiés, jamais bloquants pour l'UI ; la priorité système n'est pas abaissée en Phase 1 (limite connue).

## Modules

| Module | Responsabilité | Phase |
| --- | --- | --- |
| `dsp` | biquads, EQ 3 bandes, filtre bipolaire, crossfader, limiteur, meters | 1 |
| `deck` | consommation du ring buffer, état de lecture, underruns, `PlaybackControl` atomique, contrôleur de sync PI | 1–2 |
| `audio` | backends cpal, décodage Symphonia + seek, moteur de mixage, worker time-stretch Signalsmith, historique scratch | 1–4 |
| `analysis` | BPM, beatgrid, tonalité, énergie, forme d'onde | 1–2 |
| `library` | SQLite, migrations, ID3, crates, smart playlists | 3 |
| `streaming` | YouTube Music OAuth, cache chiffré, yt-dlp sandboxé | 3 |
| `controller` | MIDI, HID, mapping JSON, Lua sandboxé | 5 |
| `dvs` | décodage timecode Serato/Traktor/VirtualDJ | 5 |
| `ui` | rendu egui/Glow, waveforms, vu-mètres, vues | 1, 4 |
| `video` | décodage/rendu vidéo, karaoké, shaders, visualizers | 6 |
| `broadcast` | WAV/MP3/FLAC, cue, Icecast/Shoutcast | 6 |

La Phase 1 crée `src/dsp/`, `src/deck/`, `src/analysis/`, `src/audio/` et `src/ui/`. Les modules `library`, `streaming`, `controller`, `dvs`, `video` et `broadcast` seront ajoutés phase par phase, avec tests et ADR si une dépendance est introduite.

## Flux audio

```
Fichier / flux
   │ décodage (thread dédié, symphonia/ffmpeg)
   ▼
Ring buffer lock-free
   │
   ▼
Callback audio (cpal) ──► Deck DSP (EQ 3 bandes, filtre, volume)
   │
   ▼
Mixage (crossfader A/B/Thru)
   │
   ├──► CueDevice (Phase 1 : deck B pré-crossfader)
   ▼
Limiteur brickwall master (-0.3 dBFS, look-ahead ≥ 1.5 ms)
   │
   └──► MasterDevice
```

## Flux audio Phase 2

```
Fichier / flux
   │ décodage (thread dédié, symphonia) + seek sur demande (handshake avec le worker)
   ▼
Ring source lock-free
   │
   ▼
Worker stretch (thread dédié, Signalsmith Stretch, hors callback)
   │  Key Lock, pitch ±12, scratch Catmull-Rom (UI case + offset), cible Slip, seek UI/scratch
   │  Rampe de vitesse brake/start (50–2 000 ms), ring de sortie 8 192 échantillons
   ▼
PlaybackControl atomique ◄── UI (pitch, Key Lock, sync) / sync PI
   │
   ▼
Ring de lecture lock-free
   │
   ▼
Callback audio (cpal) ──► Deck (EQ 3 bandes, filtre, volume)
   │
   ▼
Mixage (crossfader A/B/Thru)
   │
   ├──► CueDevice (Phase 1 : deck B pré-crossfader)
   ▼
Limiteur brickwall master (-0.3 dBFS, look-ahead ≥ 1.5 ms)
   │
   └──► MasterDevice
```

Le worker de stretch et le décodeur ne partagent jamais de lock avec le callback : seul `PlaybackControl` (atomiques) et les ring buffers `rtrb` font le lien. Le callback ne fait que consommer le ring de lecture. Au freinage, le worker ramène sa vitesse à zéro puis le moteur retire le consumer une fois la durée de brake écoulée. Un seek demandé par `PlaybackControl::request_seek` incrémente une génération : le décodeur fait `format.seek`, acquitte puis attend que le worker ait vidé le ring source avant de reprendre le décodage ; le worker réinitialise stretch et historique, republie la position et recharge un pré-roll STFT Signalsmith de 0,15 s (`Stretch::seek`) pour éviter les ~0,15 s de silence après `reset`. Avec handshake, le décodeur seek 0,15 s en amont de la cible et le worker consomme ce pré-roll (ajouté à l'historique scratch) avant de reprendre à la position exacte ; sans handshake (tests directs), le seek vise la cible et le pré-roll décale la lecture. Le ring de sortie n'est pas purgé : jusqu'à ~85 ms d'anciens échantillons peuvent encore être lus. Les tests d'acceptation automatisés couvrent Key Lock ±20 % (< 5 cents), la dérive PI simulée sur 60 s (< 1 ms), le scratch (continuité et ratio HF synthétique < 0,01) et le seek handshaké.

Le modèle `HotCueBank` (8 pads par deck) et `beat_jump_target` vivent dans `deck::pads` ; les hot cues sont chargés et sauvegardés par piste dans un fichier TSV du répertoire de configuration standard de l'OS (`seamless/hot_cues.tsv`, clé = chemin canonique de la piste, champs échappés, écriture atomique via fichier temporaire puis renommage, préservation des autres pistes). La migration vers SQLite arrive en Phase 3. Les boutons de pad et de Beat Jump demandent un seek via `PlaybackControl`. Les boucles (manuelle In/Out ou longueur 1/32→32 temps) sont stockées dans `PlaybackControl` (`set_loop`/`loop_range`) ; le worker vérifie la fin de boucle après chaque bloc et déclenche un seek au début via le handshake, ce qui réinitialise stretch et historique et peut laisser un léger raccord (surplus ≤ 512 trames source et ~85 ms de ring de sortie).

Le Loop Roll, le Slip et le Slicer s'appuient sur `deck::pads` : `LoopRoll` réutilise la boucle worker (plage temporaire) et calcule une position virtuelle au relâchement ; `SlipClock` fait avancer une cible virtuelle dans `PlaybackControl` (`slip`/`slip_target`) et la sortie de scratch reprend sur cette cible ; `slice_range` découpe une région en 8 tranches que l'UI active momentanément dans la boucle worker puis restaure la boucle précédente au relâchement. L'horloge Slip est approximée côté UI par `dt × current_rate`, pas par les trames réellement rendues par le worker, et les transitions de Loop Roll/Slicer passent par le même seek avec les ~85 ms de ring de sortie non purgé.

L'analyse fournit `first_beat_seconds` (phase la plus probable de l'enveloppe d'onset repliée sur la période du BPM) et la beatgrid initiale démarre sur ce temps. L'UI expose un `BeatGrid` éditable par deck : premier temps, BPM/espacement, ancres multiples au temps courant et tap tempo (`bpm_from_taps`). Le couple master/follower est choisi par `sync_deck_pair` (auto, Master A ou Master B) à partir de l'état publié par le moteur (`EngineCommand::{SetTrackInfo, SetSync}` → atomiques `EngineShared::{track_bpm, sync_enabled, sync_master}` → `EngineHandle::sync_pair`). La phase de sync est calculée dans l'UI avec `BeatGrid::phase_at` à partir de `audible_position_frames` publiée par le worker : position source consommée moins la latence estimée du ring de sortie et des latences `input_latency`/`output_latency` de Signalsmith. Le correcteur PI n'est mis à jour que si `deck_playing` confirme que les deux platines sont en lecture dans le callback. L'UI affiche les latences internes Signalsmith (`stretch_latency`) et le couple maître → suiveur (`sync_pair`) ou « Sync : inactif ». Cette compensation reste une estimation, la latence du périphérique n'est pas mesurée et la dérive < 1 ms sur 60 s reste à mesurer. Un clic sur la waveform demande un seek via `PlaybackControl` et la tête de lecture suit `position_frames`.

## Stockage

- **SQLite** avec `user_version` et migrations versionnées : `tracks`, `tags`, `crates`, `crate_tracks`, `playlists`, `playlist_tracks`, `hot_cues`, `beatgrids`, `beatgrid_anchors`, `history`, `settings`. Le socle vit dans `src/library/mod.rs` (feature Cargo `library`, `rusqlite` 0.44.0 `bundled`, ADR-010) : `Library::open` (répertoire de configuration OS, `seamless/seamless.db`), `open_in_memory`, `migrate` transactionnel idempotent avec refus d'une version plus récente, `save_hot_cues`/`load_hot_cues` par chemin de piste canonique ; aucune utilisation dans le callback audio. En Phase 2, l'UI des hot cues utilise encore le fichier TSV `seamless/hot_cues.tsv` avant sa migration SQLite en Phase 3.
- Chemins via les répertoires standard de l'OS (`XDG_*`, `AppData`, `Library`) — jamais de chemin absolu hardcodé.
- Écritures atomiques ; fichiers audio personnels toujours en lecture seule.
- Cache YouTube chiffré AES-GCM, tokens OAuth chiffrés (libsodium).

## Sécurité et vie privée

- 100 % local par défaut ; aucune télémétrie.
- `yt-dlp` en sous-processus sandboxé, jamais dans le thread audio, sans contournement DRM.
- Scripts Lua sandboxés : pas d'I/O ni d'`os`, quota d'instructions.
- Aucun secret dans le dépôt ; tokens via coffre chiffré ou variables d'environnement.

## Tests et CI

- Tests unitaires par module + tests d'intégration + scénarios manuels dans `docs/manual-tests.md`.
- CI GitHub Actions sur `push` et `pull_request` : Ubuntu, macOS, Windows.
- `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, sanitizers, Miri.
- Les sanitizers utilisent `--no-default-features --features audio` (moteur, décodage, callbacks, worker Signalsmith) ; Miri reste sur `--no-default-features` car cpal/eframe/Signalsmith reposent sur des FFI non supportées. Les jobs qui compilent `audio` installent `clang` et `libclang-dev` (bindgen).
- Couverture ≥ 60 % sur `audio/` et `analysis/` à partir de la Phase 1 : mesurée à ≈ 73,4 % pour `audio/` et > 95 % pour `analysis/` ; le job CI `Coverage` vérifie le seuil global testable. ASIO/JACK et le matériel réel relèvent des tests manuels.
