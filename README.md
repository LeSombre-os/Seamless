# Seamless V2

Logiciel de DJing professionnel, temps réel, local-first et multiplateforme (Windows, macOS, Linux).

> **Chantier V2 en cours.** La version stable v1.2.1 (Python/FastAPI) reste disponible sur `main` et est archivée dans [`legacy/v1.2.1/`](legacy/v1.2.1/) sur la branche `V2`.

## État

- **Phase 0 — Fondations** : squelette Rust, CI 3 OS, documentation et stratégie de dépôt.
- **Phase 1 — Cœur audio, UI minimale, analyse** : deux platines, mixage EQ/filtre/crossfader, limiteur brickwall (master + cue), décodage Symphonia, analyse BPM/tonalité/forme d'onde en streaming et interface egui. CI 8/8 verte sur le dernier commit ; les sorties matérielles et les objectifs de latence restent à valider manuellement.
- **Phase 2 - Précision, time-stretch et performance (en cours)** : time-stretch/Key Lock et pitch ±12 via Signalsmith Stretch (MIT), brake/start configurable, scratch cubique partiel (case + offset), beatgrid éditable (premier temps, BPM, ancres, tap tempo), hot cues persistés dans un fichier de configuration, Beat Jump ±1/2/4/8/16, loops manuelle In/Out et longueur 1/32→32 temps, Loop Roll, Slip (Flux), Slicer 8 tranches et sync tempo/phase (correcteur PI UI, BPM et sélection master Auto/A/B portés par le moteur via `SetTrackInfo`/`SetSync`). La persistance SQLite de la beatgrid reste à faire ; voir [`docs/roadmap.md`](docs/roadmap.md).
- **Phase 3 — Bibliothèque, YouTube Music, Automix (en cours)** : socle SQLite versionné (`PRAGMA user_version`, migration v1 des tables de bibliothèque, hot cues, beatgrids, historique et réglages) via `rusqlite` 0.44.0 `bundled` (voir `docs/ADR-010-sqlite.md`), chemins de configuration OS ; le branchement de l'UI et l'import de la bibliothèque restent à faire.
- Les phases 3 à 6 sont décrites dans [`docs/roadmap.md`](docs/roadmap.md) et [`docs/SPEC-V2.md`](docs/SPEC-V2.md).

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
- Hot cues (8 pads colorés par deck, nommables, effaçables, persistés par piste dans un fichier TSV du répertoire de configuration `seamless/hot_cues.tsv`), Beat Jump ±1/2/4/8/16 temps et loops (manuelle In/Out, longueur 1/32→32 temps) ; le wrap de boucle passe par un seek qui réinitialise le time-stretch et peut produire un léger raccord.
- Loop Roll (1/8→2 temps, retour à la position virtuelle au relâchement), Slip (Flux, horloge virtuelle UI et reprise au seek cible) et Slicer 8 tranches momentanées restaurant la boucle précédente ; Loop Roll/Slicer s'appuient sur la boucle par wrap+seek et le Slip approxime le temps virtuel par temps réel × taux courant.

## Limites connues de la Phase 1 et de la Phase 2 en cours

- Le seek UI, les hot cues, le Beat Jump, les boucles, le Loop Roll, le Slip et le Slicer passent par `PlaybackControl` ; la commande Seek du deck reste un placeholder. Le ring source est vidé au seek et le pré-roll STFT de 0,15 s évite le silence après reset, mais le ring de sortie du worker peut encore rejouer ~85 ms d'anciens échantillons (y compris au raccord de boucle). Le Slip utilise une horloge virtuelle UI et non les trames rendues par le worker.
- Les hot cues sont persistés dans `seamless/hot_cues.tsv` (clé = chemin canonique de la piste) ; la migration SQLite et la validation réelle sur plusieurs redémarrages restent à faire en Phase 3.
- Le sync de phase utilise une position audible estimée (position source moins la latence du ring de sortie et les latences Signalsmith) et n'intègre le correcteur PI que lorsque les deux platines jouent ; les latences internes Signalsmith sont affichées dans l'UI mais la latence du périphérique n'est pas mesurée et la dérive audio réelle < 1 ms sur 60 s reste à valider.
- Le cue est le signal du deck B avant crossfader ; le routage casque complet arrive en Phase 2.
- La latence réelle, l'absence d'xrun sur 10 minutes, le rendu à 60 FPS et la précision BPM/tonalité sur un corpus réel doivent être mesurés sur matériel, conformément à [`docs/manual-tests.md`](docs/manual-tests.md).
- ASIO nécessite le SDK Steinberg et n'est pas compilé par la CI par défaut.
- La taille de buffer audio n'est pas exposée : cpal choisit la configuration du périphérique.
- L'analyse est streamée par blocs ; la beatgrid est éditable dans l'UI mais n'est pas encore persistée en base et la gestion ½/×2 reste à faire.
- Les formats autres que WAV ne sont pas couverts par une fixture automatisée ; ils relèvent de `MT-P1-02`.

## Stack

- **Rust stable**, MSRV 1.95
- `cpal`, `symphonia`, `signalsmith-stretch`, `rusqlite` (SQLite `bundled`), `eframe`/`egui` (Glow), `rtrb`, `rustfft`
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
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — architecture cible
- [`docs/roadmap.md`](docs/roadmap.md) — phases et critères d'acceptation
- [`docs/manual-tests.md`](docs/manual-tests.md) — scénarios manuels

## Licence

MIT — voir [`LICENSE`](LICENSE).
