# Seamless V2

Logiciel de DJing professionnel, temps réel, local-first et multiplateforme (Windows, macOS, Linux).

> **Chantier V2 en cours.** La version stable v1.2.1 (Python/FastAPI) reste disponible sur `main` et est archivée dans [`legacy/v1.2.1/`](legacy/v1.2.1/) sur la branche `V2`.

## État

- **Phase 0 — Fondations** : squelette Rust, CI 3 OS, documentation et stratégie de dépôt.
- **Phase 1 — Cœur audio, UI minimale, analyse** : deux platines, mixage EQ/filtre/crossfader, limiteur brickwall (master + cue), décodage Symphonia, analyse BPM/tonalité/forme d'onde en streaming et interface egui. CI 8/8 verte sur le dernier commit ; les sorties matérielles et les objectifs de latence restent à valider manuellement.
- **Phase 2 — Précision, time-stretch et performance** : time-stretch/Key Lock et pitch ±12 via Signalsmith Stretch (MIT), brake/start configurable, scratch cubique partiel (case + offset), beatgrid éditable persistée en SQLite, hot cues persistés en SQLite (migration unique du TSV historique), Beat Jump ±1/2/4/8/16, loops manuelle In/Out et longueur 1/32→32 temps, Loop Roll, Slip (Flux), Slicer 8 tranches et sync tempo/phase (correcteur PI UI, BPM et sélection master Auto/A/B portés par le moteur via `SetTrackInfo`/`SetSync`). Validations automatisées vertes ; mesures matérielles à faire.
- **Phase 3 — Bibliothèque, YouTube Music, Automix (API + UI minimale)** : SQLite v2 (`tracks`, pochettes, cache chiffré AES-GCM, tokens OAuth XSalsa20Poly1305), import parallèle avec ID3v2.3/2.4, doublons et pochettes fail-safe, crates/playlists/smart playlists, recherche floue et tri multi-colonnes, suggestions BPM ±3 %/Camelot, historique et plan automix, OAuth PKCE YouTube Music et `yt-dlp` derrière transports mockés, avertissement CGU. UI minimale : import par dossier, recherche/tri, liste avec chargement A/B, création crate/smart, suggestions/automix ; l'import réel d'un corpus 10k, l'écoute automix et les flux OAuth/yt-dlp réels restent à valider (voir `docs/phase-2-todo.md` et `docs/manual-tests.md`).
- **Phase 4 — Effets, Sampler, Stems IA, 4 platines (en cours)** : **4.1 Effets** implémenté en Rust pur (15 types Sound Color FX/Beat FX BPM-sync, 3 slots par deck + 3 master, Qté/Mix dry-wet, état préalloué, paramètres atomiques, limiteur brickwall toujours dernier, UI 3 slots par deck et master ; tests DSP/moteur/absence d'allocation verts). **4.2 Sampler**, **4.3 Stems IA (Demucs ONNX)** et **4.4 mode 4 platines** ne sont pas encore implémentés ; les validations réelles CPU < 5 %, écoute sans clic/saturation et stems ≥ 1× temps réel restent à faire (voir [`docs/phase-4-todo.md`](docs/phase-4-todo.md)).
- Les phases 4 à 6 sont décrites dans [`docs/roadmap.md`](docs/roadmap.md) et [`docs/SPEC-V2.md`](docs/SPEC-V2.md).

## Fonctionnalités Phase 1

- Moteur temps réel sans allocation dans le callback (`cargo test --test no_alloc`).
- Deux platines avec ring buffers lock-free, lecture/pause/stop et cue au début.
- EQ 3 bandes avec kill, filtre bipolaire résonant, crossfader Smooth/Scratch/Dip, mode Thru.
- Limiteur brickwall master à -0,3 dBFS avec look-ahead de 1,5 ms minimum.
- Décodage MP3, WAV, FLAC, AIFF, OGG/Vorbis, AAC/M4A via `symphonia`.
- Analyse BPM, tonalité Camelot, énergie et forme d'onde colorisée low/mid/high.
- Interface sombre egui, chargement par champ de chemin ou glisser-déposer, choix du backend et des périphériques, compteurs FPS/xruns.
- Backends `cpal` : WASAPI, CoreAudio, ALSA ; ASIO et JACK sont optionnels.

## Fonctionnalités Phase 2 (en cours)

- Time-stretch et pitch ±12 demi-tons par worker Signalsmith Stretch hors callback ; Key Lock active/désactive la transposition.
- Scratch avec historique de 3 s, interpolation Catmull-Rom et fondu ; case Scratch et slider d'offset signé -3..+3 s ; offset positif borné à la trame la plus récente.
- Sync tempo + phase entre les deux decks via un correcteur PI côté UI ; BPM analysé, cases Sync et sélection du master automatique ou forcée sur le Deck A/B portés côté moteur (`SetTrackInfo`/`SetSync`, `sync_pair`) ; le master et son pitch pilotent le follower ; les latences internes Signalsmith et le couple maître → suiveur sont affichés dans l'UI.
- Brake/start configurable (50–2 000 ms) : rampe de vitesse linéaire dans le worker, sliders par deck et bouton Stop qui freine avant l'arrêt.
- Beatgrid éditable : premier temps détecté (`first_beat_seconds`), réglage du premier temps et du BPM, ancres multiples au temps courant, suppression d'ancre et tap tempo ; la phase de sync utilise la grille éditée.
- Seek du décodeur sur demande (`PlaybackControl::request_seek`) avec handshake générationnel décodeur/worker qui vide le ring source et pré-roll STFT Signalsmith de 0,15 s (pour éviter le silence après reset) ; clic dans la waveform et tête de lecture suivant la position.
- Hot cues (8 pads colorés par deck, nommables, effaçables, persistés par piste en SQLite `seamless/seamless.db` avec migration unique de l'ancien TSV `seamless/hot_cues.tsv`), Beat Jump ±1/2/4/8/16 temps et loops (manuelle In/Out, longueur 1/32→32 temps) ; le wrap de boucle passe par un seek qui réinitialise le time-stretch et peut produire un léger raccord.
- Loop Roll (1/8→2 temps, retour à la position virtuelle au relâchement), Slip (Flux, horloge virtuelle UI et reprise au seek cible) et Slicer 8 tranches momentanées restaurant la boucle précédente ; Loop Roll/Slicer s'appuient sur la boucle par wrap+seek et le Slip approxime le temps virtuel par temps réel × taux courant.

## Fonctionnalités Phase 3 (API + UI minimale)

- Bibliothèque SQLite versionnée v2, hot cues et beatgrid persistés par piste, migration unique de l'ancien TSV `seamless/hot_cues.tsv`.
- Import parallèle par dossier avec ID3v2.3/2.4, empreinte SHA-256, détection de doublons et pochettes MusicBrainz/Cover Art Archive fail-safe (réseau mocké dans les tests).
- Crates, playlists manuelles/smart (règles BPM, tonalité, énergie, etc.), recherche floue et tri multi-colonnes.
- Aide à la sélection BPM ±3 %/Camelot compatible, historique et plan automix fade/cut/tempo match.
- YouTube Music : OAuth PKCE, tokens XSalsa20Poly1305, cache AES-256-GCM, recherche/playlists, `yt-dlp` sans shell derrière un runner mocké, avertissement CGU dans l'UI.

## Fonctionnalités Phase 4 (implémentation locale terminée)

- 15 effets internes préalloués : Sound Color FX Filter, Noise, Jet, Space ; Beat FX Echo, Delay, Reverb, Flanger, Phaser, Bitcrusher, Gate, Roll, Spiral, Trans (plus Bypass).
- Chaîne de 3 slots par deck et de 3 slots master (`EffectChain<3>`), réglage Qté (amount) et Mix (dry/wet) par slot, effets rythmiques synchronisés au BPM du deck.
- Ordre du callback : EQ 3 bandes → filtre bipolaire → effets du deck → mixage/crossfader ; effets master après le mixage puis limiteur brickwall toujours dernier ; cue B prélevé après les effets du deck.
- Paramètres exposés par atomiques (`EngineHandle::set_deck_effect`/`set_master_effect`), buffers et états alloués à la construction, aucun allocation/log/I/O dans le callback (test `engine_render_with_active_effects_does_not_allocate`).
- UI : 3 combos + sliders Qté/Mix par deck et pour le master ; vue Starter 2 / Pro 4 platines, volumes et cue configurables.
- Sampler (`src/audio/sampler.rs`) : 16 pads × 8 banques préalloués, modes One-shot/Loop/Gate, routage Master/Cue, sync BPM et phase, Loop Recorder deck/master → pad sans allocation dans le callback ; panneau UI Sampler.
- Stems (`src/audio/stems.rs`) : pipeline OLA 2 s / overlap 0,5 s, 4 bus Vocals/Drums/Bass/Other, EQ 3 bandes, filtre et gain par stem, mode Stems EQ ; séparateur abstrait et repli déterministe.
- Moteur 4 platines (`DECK_COUNT = 4`) : EQ, filtres, effets, volume et underruns par deck ; crossfader A/B inchangé, C/D mixés par volume, cue sélectionnable.
- Limites : VST3/AU et Demucs ONNX non embarqués (ADR-014/015), validations réelles CPU/écoute/SNR/stabilité à faire.

## Fonctionnalités Phase 5 (abstractions et backend virtuel terminés)

- `src/controller/` : parseur/encodeur MIDI (Note, CC, Pitch Bend), HID abstrait, mapping JSON versionné (`version: 1`) avec hot-reload, MIDI Learn persistant, LED feedback MIDI OUT, écrans jogwheel Pioneer/Denon/Numark (trames locales) ; `VirtualMidiBackend`/`VirtualHidBackend` et `MidiInput`/`HidInput`.
- `src/controller/lua.rs` : Lua 5.4 sandboxé via `mlua 0.12.3` (`lua54`, `vendored`, MIT — ADR-016), globals dangereux retirés, API `deck`/`fx`/`sampler`, quota d'instructions et actions accumulées hors callback audio.
- `src/dvs.rs` : générateur/décodeur de timecode synthétique pour Serato/Traktor/VirtualDJ (position/pitch/vitesse/confiance/format), sans allocation dans `process_block`.
- UI panneau « Contrôleurs » : simulation DDJ-400 virtuelle, Learn/LED/écrans, HID virtuel, DVS synthétique et exécution de scripts Lua.
- Limites : `midir`/`hidapi` non activés par défaut (CI sans `libudev`, matériel absent — ADR-017) ; protocoles DVS réels, carte phono, DDJ-400/LEDs/écrans physiques et latences restent `[ ]` (MT-P5-01 à MT-P5-03).

## Fonctionnalités Phase 6 (implémentation locale terminée, validations réelles restantes)

- Enregistrement maître (`src/audio/record.rs`) : prises lock-free post-limiteur, WAV 24-bit, MP3 320 et FLAC, marqueurs et feuille `.cue` ; encodage dans un thread dédié, sans allocation dans le callback audio.
- Diffusion (`src/broadcast.rs`) : client HTTP `PUT` Icecast/Shoutcast avec Basic Auth et en-têtes `icy-*`, encodage MP3 320.
- Vidéo (`src/video.rs`) : sondage MP4/MKV/AVI/MOV, transitions synchronisées au crossfader, LUT `.cube`, flou, glitch, visualiseur FFT et pipeline CPU de référence ; panneau UI avec aperçu et plein écran.
- Karaoké (`src/karaoke.rs`) : parseur CD+G, rendu 300×216, association MP3+G et lecture dans l'UI.
- Limites : décodage réel des flux vidéo, backends GPU OpenGL/Vulkan/DirectX, serveur Icecast/Shoutcast audible, capture OBS, synchronisation visible ±1 frame et karaoké MP3+G réel restent `[ ]` (ADR-018/019, MT-P6-01 à MT-P6-05). `flacenc` accumule les échantillons FLAC en mémoire jusqu'à l'arrêt.

## Limites connues des Phases 1 à 4

- Phase 4.1 : seuls les 15 effets internes sont disponibles ; l'hôte VST3/AU sandboxé n'est pas implémenté et aucun effet n'a été validé à l'écoute sur matériel réel. Le CPU audio avec 3 effets/deck + 3 master (< 5 % visé), l'absence de clic/saturation à l'écoute et la stabilité en charge restent à mesurer (MT-P4-01). Les effets sont appliqués par blocs dans le callback avec des buffers préalloués, sans I/O ni allocation.
- Phase 4.2 à 4.4 : sampler, pipeline/mixeur Stems et vue Pro 4 platines sont implémentés et couverts par tests unitaires/moteur/`no_alloc` ; le séparateur neuronal Demucs v4 htdemucs ONNX Runtime et l'hôte VST3/AU ne sont pas embarqués. Les validations réelles (SNR > 40 dB sur 30 s, ≥ 1× temps réel, stabilité 4 platines 30 min, CPU < 5 %, écoute) restent `[ ]` (MT-P4-02 à MT-P4-04, ADR-014/015).

- Le seek UI, les hot cues, le Beat Jump, les boucles, le Loop Roll, le Slip et le Slicer passent par `PlaybackControl` ; la commande Seek du deck reste un placeholder. Le ring source est vidé au seek et le pré-roll STFT de 0,15 s évite le silence après reset, mais le ring de sortie du worker peut encore rejouer ~85 ms d'anciens échantillons (y compris au raccord de boucle). Le Slip utilise une horloge virtuelle UI et non les trames rendues par le worker.
- Les hot cues et la beatgrid sont persistés en SQLite (`seamless/seamless.db`) ; l'ancien TSV est importé une fois puis conservé en fallback si la base est indisponible. La validation matérielle multi-redémarrages reste à faire.
- UI Phase 3 minimale : import par champ dossier, recherche/tri, liste avec chargement A/B, création de crate/smart playlist et boutons suggestions/automix ; glisser-déposer vers la bibliothèque, édition complète des crates/playlists et lecture automix réelle ne sont pas branchés.
- YouTube Music : OAuth/API/yt-dlp réels et protection de la clé maîtresse hors base restent à valider ; l'UI affiche l'avertissement CGU sans effectuer d'appel réseau.
- Import réel d'un corpus 10 000 fichiers (< 2 min, DB < 500 Mo), écoute automix de 5 morceaux sans silence/clic, qualité ID3/pochettes sur fichiers réels et 60 FPS UI non mesurés.
- Le sync de phase utilise une position audible estimée (position source moins la latence du ring de sortie et les latences Signalsmith) et n'intègre le correcteur PI que lorsque les deux platines jouent ; les latences internes Signalsmith sont affichées dans l'UI mais la latence du périphérique n'est pas mesurée et la dérive audio réelle < 1 ms sur 60 s reste à valider.
- Le cue est le signal du deck B avant crossfader ; le routage casque complet reste à améliorer.
- La latence réelle, l'absence d'xrun sur 10 minutes, le rendu à 60 FPS et la précision BPM/tonalité sur un corpus réel doivent être mesurés sur matériel, conformément à [`docs/manual-tests.md`](docs/manual-tests.md).
- ASIO nécessite le SDK Steinberg et n'est pas compilé par la CI par défaut.
- La taille de buffer audio n'est pas exposée : cpal choisit la configuration du périphérique.
- La gestion ½/×2 de la beatgrid reste à faire.
- Les formats autres que WAV ne sont pas couverts par une fixture automatisée ; ils relèvent de `MT-P1-02`.

## Stack

- **Rust stable**, MSRV 1.95
- `cpal`, `symphonia`, `signalsmith-stretch`, `rusqlite` (SQLite `bundled`), `ureq` (TLS), `serde_json`, `sha2`, `base64`, `rand`, `aes-gcm`, `crypto_secretbox`, `eframe`/`egui` (Glow), `rtrb`, `rustfft`, `hound`, `flacenc`, `chelys-mp3` (Phase 6 optionnelle)
- CI : GitHub Actions, matrice Ubuntu / macOS / Windows, `rustfmt`, `clippy`, sanitizers, Miri, couverture ≥ 60 % sur le code testable

## Démarrage

```bash
cargo run
cargo test --all-targets
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo build --release
cargo llvm-cov --all-targets --ignore-filename-regex '(ui/|main\.rs)' --fail-under-lines 60
```

ASIO/JACK ne sont pas activés par défaut. Pour ASIO, définir `CPAL_ASIO_DIR` vers le SDK Steinberg puis compiler avec `--features asio` ; cette variante n'est pas couverte par la CI.

`signalsmith-stretch` compile un wrapper C++ et utilise `bindgen` : un compilateur C++ et `libclang` sont requis. La CI installe `clang` et `libclang-dev` sous Linux ; localement, définir `LIBCLANG_PATH` vers le dossier contenant `libclang` si le build ne le trouve pas.

## Documentation

- [`docs/SPEC-V2.md`](docs/SPEC-V2.md) — spécification complète
- [`docs/ADR-000-stack.md`](docs/ADR-000-stack.md) — choix Rust
- [`docs/ADR-001-strategie-depot.md`](docs/ADR-001-strategie-depot.md) — branche `V2`
- [`docs/ADR-003-cpal.md`](docs/ADR-003-cpal.md) — sortie audio
- [`docs/ADR-009-signalsmith-stretch.md`](docs/ADR-009-signalsmith-stretch.md) — time-stretch (Signalsmith Stretch MIT, remplace RubberBand GPL)
- [`docs/ADR-010-sqlite.md`](docs/ADR-010-sqlite.md) — SQLite bibliothèque (`rusqlite` bundled)
- [`docs/ADR-011-http-json.md`](docs/ADR-011-http-json.md) — HTTP/TLS et JSON (`ureq`, `serde_json`)
- [`docs/ADR-012-crypto-primitives.md`](docs/ADR-012-crypto-primitives.md) — SHA-256, base64url et aléa (`sha2`, `base64`, `rand`)
- [`docs/ADR-013-chiffrement-local.md`](docs/ADR-013-chiffrement-local.md) — tokens XSalsa20Poly1305 et cache AES-256-GCM
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — architecture cible
- [`docs/roadmap.md`](docs/roadmap.md) — phases et critères d'acceptation
- [`docs/manual-tests.md`](docs/manual-tests.md) — scénarios manuels

## Licence

MIT — voir [`LICENSE`](LICENSE).
