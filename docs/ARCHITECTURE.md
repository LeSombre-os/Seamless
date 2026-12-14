# Architecture cible — Seamless V2

## Vue d'ensemble

Seamless V2 est une application desktop native en Rust, local-first, organisée autour d'un moteur audio temps réel strict. L'interface, la bibliothèque, l'analyse, les stems IA, le réseau et la vidéo vivent hors du thread audio.

```
┌─────────────────────────────────────────────────────────────┐
│ UI (egui/wgpu) — ≥ 60 FPS                                    │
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
7. **Analyse, DB, IA, réseau** dans des threads à priorité plus basse, jamais bloquants pour l'UI.

## Modules

| Module | Responsabilité | Phase |
| --- | --- | --- |
| `core` | types partagés, commandes, événements, configuration | 0–1 |
| `audio` | backends, deck, mixer, DSP, effets, stems, sync | 1–4 |
| `analysis` | BPM, beatgrid, tonalité, structure, énergie | 1–2 |
| `library` | SQLite, migrations, ID3, crates, smart playlists | 3 |
| `streaming` | YouTube Music OAuth, cache chiffré, yt-dlp sandboxé | 3 |
| `controller` | MIDI, HID, mapping JSON, Lua sandboxé | 5 |
| `dvs` | décodage timecode Serato/Traktor/VirtualDJ | 5 |
| `ui` | rendu egui/wgpu, waveforms, vu-mètres, vues | 1, 4 |
| `video` | décodage/rendu vidéo, karaoké, shaders, visualizers | 6 |
| `broadcast` | WAV/MP3/FLAC, cue, Icecast/Shoutcast | 6 |

La Phase 0 ne crée que `src/lib.rs` et `src/main.rs`. Les modules sont ajoutés phase par phase, avec tests et ADR si une dépendance est introduite.

## Flux audio

```
Fichier / flux
   │ décodage (thread dédié, symphonia/ffmpeg)
   ▼
Ring buffer lock-free
   │
   ▼
Callback audio (cpal) ──► Deck DSP (pitch, time-stretch, EQ, filtre, effets)
   │
   ▼
Mixage (crossfader A/B/Thru, sampler, stems)
   │
   ▼
Limiteur brickwall master (-0.3 dBFS, look-ahead ≥ 1.5 ms)
   │
   ├──► MasterDevice
   └──► CueDevice (routing PFL)
```

## Stockage

- **SQLite** avec `user_version` et migrations versionnées : `tracks`, `tags`, `crates`, `crate_tracks`, `playlists`, `playlist_tracks`, `hot_cues`, `beatgrids`, `history`, `settings`.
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
- Couverture ≥ 60 % sur `audio/` et `analysis/` à partir de la Phase 1.
