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
| `dsp` | biquads, EQ 3 bandes, filtre bipolaire, crossfader, limiteur, meters, effets préalloués | 1, 4 |
| `deck` | consommation du ring buffer, état de lecture, underruns, `PlaybackControl` atomique, contrôleur de sync PI | 1–2 |
| `audio` | backends cpal, décodage Symphonia + seek, moteur de mixage, worker time-stretch Signalsmith, historique scratch | 1–4 |
| `analysis` | BPM, beatgrid, tonalité, énergie, forme d'onde | 1–2 |
| `library` | SQLite v2, migrations, ID3, import/doublons/pochettes, recherche, crates, smart playlists, aide à la sélection, automix, OAuth YouTube Music, cache chiffré, yt-dlp | 3 |
| `streaming` | intégré à `library` en Phase 3 (OAuth, cache chiffré, `yt-dlp` sandboxé derrière runner mockable) | 3 |
| `controller` | MIDI, HID, mapping JSON, Lua sandboxé | 5 |
| `dvs` | décodage timecode Serato/Traktor/VirtualDJ | 5 |
| `ui` | rendu egui/Glow, waveforms, vu-mètres, vues | 1, 4 |
| `video` | décodage/rendu vidéo, karaoké, shaders, visualizers | 6 |
| `broadcast` | WAV/MP3/FLAC, cue, Icecast/Shoutcast | 6 |

La Phase 1 crée `src/dsp/`, `src/deck/`, `src/analysis/`, `src/audio/` et `src/ui/`. La Phase 3 ajoute `src/library/` (feature Cargo `library`, modules `http`, `id3`, `import`, `rules`, `automix`, `youtube`) ; les modules `controller`, `dvs`, `video` et `broadcast` seront ajoutés phase par phase, avec tests et ADR si une dépendance est introduite.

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

Le modèle `HotCueBank` (8 pads par deck) et `beat_jump_target` vivent dans `deck::pads` ; les hot cues sont chargés et sauvegardés par piste via `Library::load_hot_cues`/`save_hot_cues` en SQLite (`seamless/seamless.db`, clé = chemin canonique de la piste), avec repli sur le fichier TSV `seamless/hot_cues.tsv` si la base est indisponible. Au démarrage, `Library::import_legacy_hot_cues` importe une seule fois le TSV historique (`seamless-hot-cues-v1`, marqueur `settings`) sans écraser les cues déjà en base. La beatgrid est également persistée en SQLite (`save_beatgrid`/`load_beatgrid`) et les écritures SQLite restent hors du callback audio. Les boutons de pad et de Beat Jump demandent un seek via `PlaybackControl`. Les boucles (manuelle In/Out ou longueur 1/32→32 temps) sont stockées dans `PlaybackControl` (`set_loop`/`loop_range`) ; le worker vérifie la fin de boucle après chaque bloc et déclenche un seek au début via le handshake, ce qui réinitialise stretch et historique et peut laisser un léger raccord (surplus ≤ 512 trames source et ~85 ms de ring de sortie).

Le Loop Roll, le Slip et le Slicer s'appuient sur `deck::pads` : `LoopRoll` réutilise la boucle worker (plage temporaire) et calcule une position virtuelle au relâchement ; `SlipClock` fait avancer une cible virtuelle dans `PlaybackControl` (`slip`/`slip_target`) et la sortie de scratch reprend sur cette cible ; `slice_range` découpe une région en 8 tranches que l'UI active momentanément dans la boucle worker puis restaure la boucle précédente au relâchement. L'horloge Slip est approximée côté UI par `dt × current_rate`, pas par les trames réellement rendues par le worker, et les transitions de Loop Roll/Slicer passent par le même seek avec les ~85 ms de ring de sortie non purgé.

L'analyse fournit `first_beat_seconds` (phase la plus probable de l'enveloppe d'onset repliée sur la période du BPM) et la beatgrid initiale démarre sur ce temps. L'UI expose un `BeatGrid` éditable par deck : premier temps, BPM/espacement, ancres multiples au temps courant et tap tempo (`bpm_from_taps`). Le couple master/follower est choisi par `sync_deck_pair` (auto, Master A ou Master B) à partir de l'état publié par le moteur (`EngineCommand::{SetTrackInfo, SetSync}` → atomiques `EngineShared::{track_bpm, sync_enabled, sync_master}` → `EngineHandle::sync_pair`). La phase de sync est calculée dans l'UI avec `BeatGrid::phase_at` à partir de `audible_position_frames` publiée par le worker : position source consommée moins la latence estimée du ring de sortie et des latences `input_latency`/`output_latency` de Signalsmith. Le correcteur PI n'est mis à jour que si `deck_playing` confirme que les deux platines sont en lecture dans le callback. L'UI affiche les latences internes Signalsmith (`stretch_latency`) et le couple maître → suiveur (`sync_pair`) ou « Sync : inactif ». Cette compensation reste une estimation, la latence du périphérique n'est pas mesurée et la dérive < 1 ms sur 60 s reste à mesurer. Un clic sur la waveform demande un seek via `PlaybackControl` et la tête de lecture suit `position_frames`.

## Stockage et flux Phase 3

- **SQLite** avec `user_version` = 2 et migrations versionnées : `tracks`, `tags`, `crates`, `crate_tracks`, `playlists`, `playlist_tracks`, `hot_cues`, `beatgrids`, `beatgrid_anchors`, `history`, `settings` (v1) puis `covers`, `cache_entries`, `oauth_tokens` (v2). Le module `src/library/mod.rs` (feature Cargo `library`, `rusqlite` 0.44.0 `bundled`, ADR-010) fournit `Library::open` (répertoire de configuration OS, `seamless/seamless.db`), `open_in_memory`, `migrate` transactionnel idempotent avec refus d'une version plus récente, hot cues/beatgrid par chemin canonique, recherche floue/tri multi-colonnes, crates/playlists/smart rules, historique, pochettes, tokens OAuth et cache chiffrés ; aucune utilisation dans le callback audio.
- **Bibliothèque** : `src/library/import.rs` (scan récursif, SHA-256 en parallèle, ID3v2.3/2.4, doublons, pochettes MusicBrainz/Cover Art Archive fail-safe), `rules.rs` (smart playlists), `automix.rs` (suggestions BPM ±3 %/Camelot, plan fade/cut/tempo match), `http.rs` (trait `HttpTransport` mockable, `UreqHttp`), `youtube.rs` (OAuth PKCE, jetons XSalsa20Poly1305, cache AES-256-GCM, `yt-dlp` en sous-processus sans shell). Les tests utilisent des transports/runner simulés ; aucun appel réseau réel n'est fait au démarrage de l'UI.
- **UI** : panneau Bibliothèque minimal (import par dossier, recherche/tri, chargement A/B, création crate/smart, suggestions/automix, avertissement CGU YouTube) ; hot cues et beatgrid écrits en SQLite, migration unique du TSV historique.
- Chemins via les répertoires standard de l'OS (`XDG_*`, `AppData`, `Library`) — jamais de chemin absolu hardcodé.
- Écritures atomiques (ID3, fichiers temporaires) ; fichiers audio personnels toujours en lecture seule.
- Cache YouTube chiffré AES-GCM, tokens OAuth chiffrés XSalsa20Poly1305 compatible libsodium ; clés 32 octets fournies par l'appelant et jamais stockées en base (protection de la clé maîtresse via trousseau OS à brancher).

## Flux audio Phase 4 (4.1 effets)

```
Deck : EQ 3 bandes → filtre bipolaire → effets du deck (3 slots, dry/wet) ──► cue B (post-effets deck)
                                                │
                                                ▼
Mixage crossfader A/B/Thru × volume master → effets master (3 slots, dry/wet)
                                                │
                                                ▼
Limiteur brickwall master (-0.3 dBFS, look-ahead ≥ 1.5 ms) → MasterDevice
```

- `src/dsp/effects.rs` implémente `EffectKind` (Bypass + 15 effets), `EffectSlot` et `EffectChain<const N: usize>` avec buffers, filtres et états alloués à la construction ; aucun buffer n'est créé ni libéré dans `Engine::render`.
- `EngineHandle::set_deck_effect`/`set_master_effect` publient type, Qté et Mix par atomiques dans `EngineShared` ; le callback les relit par bloc. Les effets rythmiques utilisent le BPM du deck publié par `track_bpm()` (120 par défaut).
- Les 3 effets de chaque deck sont appliqués après EQ/filtre et avant le cue B ; les 3 effets master sont appliqués après le mixage et **avant** le limiteur brickwall, qui reste toujours le dernier étage de la chaîne master.
- Validation locale automatisée : tests DSP (bypass transparent, chaque effet borné/non silencieux), tests moteur (paramètres bornés, effet actif audible, limiteur dernier) et test `no_alloc` avec 3 effets/deck + 3 master actifs. Les validations réelles d'écoute, de CPU < 5 % et de stabilité restent à faire (`MT-P4-01`, `docs/phase-4-todo.md`).
- 4.2 sampler, 4.3 stems Demucs ONNX et 4.4 mode 4 platines ne sont pas encore implémentés ; l'hôte VST3/AU sandboxé reste à concevoir (ADR/licence).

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

## Flux audio Phase 4 (sampler, stems, 4 platines)

- Le moteur gere `DECK_COUNT = 4` (A/B/C/D). Le crossfader et la sync restent sur A/B ; C/D sont mixees par leur volume et le cue est selectionnable (`EngineShared::cue_deck`). Chaque deck possede EQ 3 bandes, filtre bipolaire, 3 slots d'effets et publie underruns/lecture/track BPM.
- Le sampler prealloue 128 pads (8 banques x 16), avec modes One-shot/Loop/Gate, routage Master/Cue et sync BPM/phase (`master_beat_phase`). Les commandes `EngineCommand` transferent samples et captures par `Arc<SamplerSample>` ; les anciens samples sont retires vers l'UI via un ring dedie (`EngineHandle::drain_retired`), jamais liberes dans le callback.
- Le Loop Recorder cree un `Arc<SamplerSample>` cote UI et le remplit via `Arc::get_mut` dans le callback (`CaptureSource::Deck` post-effets ou `Master` post-limiteur) sans allocation.
- Les Stems (`src/audio/stems.rs`) fournissent le fenetrage OLA 2 s / overlap 0,5 s, 4 bus et `StemsMixer` prealloue (EQ/filtre/gain par stem, mode Stems EQ). Le separateur est un trait ; le repli deterministe sert aux tests. Demucs ONNX Runtime n'est pas embarque (ADR-014).
- Ordre du callback par bloc : rendu des 4 decks -> EQ -> filtre -> effets deck -> mixage A/B + C/D + volume master -> sampler -> effets master -> limiteur master -> cue limiter. Le limiteur master reste toujours le dernier etage.
- `tests/no_alloc.rs` couvre le rendu avec effets actifs et sampler actif.

## Contrôleurs, scripts Lua et DVS (Phase 5)

- `src/controller/` definit les traits `MidiBackend` et `HidBackend` avec des backends virtuels en memoire (`VirtualMidiBackend`, `VirtualHidBackend`) ; aucun backend materiel (`midir`/`hidapi`) n'est compile par defaut (ADR-017, CI sans libudev).
- `MidiInput` et `HidInput` exposent enumeration, ouverture, polling et envoi. Le mapping JSON versionne (`version: 1`) vit dans `MappingStore` avec sauvegarde atomique par fichier, MIDI Learn (`arm_learn` puis `handle_message`) et rechargement a chaud (`reload_if_changed`).
- Les ecrans jogwheel Pioneer/Denon/Numark utilisent des trames locales documentees et `display_text` ; les LED sortent via `send_led_feedback` (Note On 127 / Note Off 0).
- `LuaSandbox` (`mlua 0.12.3`, Lua 5.4 vendored, ADR-016) retire os/io/package/debug/dofile/loadfile/load/require/coroutine/string.dump, expose deck/fx/sampler et applique un quota d'instructions par hook. Les callbacks produisent des `ScriptAction` consommees hors callback audio.
- `src/dvs.rs` genere et decode un timecode stereo synthetique en quadrature (Serato 1 kHz, Traktor 2 kHz, VirtualDJ 1,5 kHz) : `DvsDecoder::process_block` est sans allocation, retourne position/pitch/vitesse/confiance/format et ignore silence/NaN/entree impaire. Les protocoles reels et l'entree phono restent a valider.

## Enregistrement, diffusion, video et karaoke (Phase 6)

- Le moteur expose deux prises master lock-free (`MASTER_TAP_COUNT = 2`) alimentees apres le limiteur brickwall ; l'attache/detachement passe par le ring de commandes et les producteurs retires sont liberes hors callback (`retire_taps` / `drain_retired`).
- `src/audio/record.rs` encode en WAV 24-bit (`hound`), MP3 320 (`chelys-mp3`) ou FLAC (`flacenc`, echantillons accumules en memoire jusqu'a l'arret) dans un thread dedie et ecrit les feuilles `.cue`. `src/broadcast.rs` envoie le MP3 320 en HTTP `PUT` vers Icecast/Shoutcast avec `Authorization: Basic` et en-tetes `icy-*` (ADR-018).
- `src/video.rs` fournit le pipeline CPU de reference : sondage de conteneurs MP4/MKV/AVI/MOV, transitions `Cut`/`Crossfade`/`Wipe`/`Glitch` pilotees par le crossfader, `ColorLut` `.cube` trilineraire, flou boite, glitch deterministe et `FftVisualizer` (`rustfft`). Aucun decodage video reel ni backend GPU n'est embarque (ADR-019).
- `src/karaoke.rs` parse les paquets CD+G de 24 octets (palette 12 bits, tuiles 6x12, memoire/bordure/defilement/transparence), associe MP3 et `.cdg` et rend en 300x216 a 300 paquets/s.
- `src/ui/phase6.rs` expose le panneau enregistrement/`.cue`, diffusion, video (apercu CPU synthetique, LUT, flou, glitch, FFT, plein ecran) et karaoke (lancement sur la platine A). Les validations materielles, serveur et GPU restent `[ ]`.
