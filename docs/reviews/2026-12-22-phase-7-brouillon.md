# Revue avant push — Phase 7 brouillon (télémétrie, checklist, packaging)

- **Date** : 2026-12-22
- **Branche** : `V2`
- **Base** : `a1697b9` + working tree (lot Phase 7 isolé ; d'autres lots sont
  présents dans le même working tree et ne sont pas relus ici)
- **Périmètre** : télémétrie locale xruns/latences, checklist matérielle
  guidée, scripts/documentation de packaging multi-OS. Aucune signature réelle.

## Changements relus

- `src/audio/engine.rs` :
  - `EngineShared` : deux atomics `buffer_frames: AtomicU32` et
    `sampler_active_pads: AtomicU32`, initialisés à 0, lus par
    `buffer_frames()` et `sampler_active_pads()`.
  - `Engine::render` : `buffer_frames` écrit une fois par bloc (valeur bornée
    à `u32::MAX`), `sampler_active_pads` écrit en fin de bloc via
    `Sampler::active_count()`. Uniquement des stores `Relaxed` : aucune
    allocation, aucun lock, aucun log, aucune I/O dans le callback.
  - `EngineHandle` : `sample_rate()` et `limiter_latency_frames()` exposés ;
    la latence du limiteur est lue à la construction de l'engine.
- `src/lib.rs` : `pub mod diagnostics;` sous `#[cfg(feature = "audio")]`.
- `src/diagnostics.rs` (nouveau) :
  - `JOURNAL_CAPACITY = 64`.
  - `CounterKind::{Xrun, DeckUnderrun(usize), CueOverflow, CueUnderrun,
    DeviceError, MasterTapOverflow(usize)}`.
  - `AudioSnapshot` (`Debug, Clone, Copy, PartialEq, Eq`) avec
    `AudioSnapshot::capture(&EngineHandle)`, `error_total()`,
    `playing_decks()`, `buffer_latency_ms()`, `limiter_latency_ms()`,
    `known_latency_ms()`. Champs : compteurs xrun/underrun/overflow/device,
    overflows par prise master, platines en lecture, effets actifs (deck et
    master), prises master branchées/actives, pads sampler actifs, Loop
    Recorder, `sample_rate`, `buffer_frames`, `limiter_latency_frames`.
  - `DiagnosticsEvent { kind, total, delta, buffer_frames, sample_rate }`.
  - `DiagnosticsMonitor` : journal circulaire préalloué
    `[Option<DiagnosticsEvent>; 64]`, `observe(snapshot) -> usize` (premier
    appel = référence, puis un événement par compteur dont le delta est > 0),
    `events()`, `last()`, `len()`, `is_empty()`, `clear()`, `Default`.
    Collecte côté handle/UI, aucun horodatage interne.
- `tests/diagnostics.rs` (nouveau) : 3 tests d'intégration avec allocateur
  compteur local au fichier (thread-local, même motif que `tests/no_alloc.rs`
  qui n'est pas modifié) : snapshot réel du moteur (underrun platine, overflow
  prise master, effets, pads sampler, latences), deltas via `EngineShared`,
  absence d'allocation de `capture`/`observe`.
- `scripts/build-release.ps1` / `scripts/build-release.sh` (nouveaux) :
  refus d'un working tree sale (`-AllowDirty`/`--allow-dirty`), fmt + clippy +
  tests sauf `-SkipTests`/`--skip-tests`, `cargo build --locked --release`,
  archive `target/dist/seamless-<version>-<os>-<arch>.{zip,tar.gz}` avec
  binaire + `README.md` + `LICENSE`, SHA-256 affiché. Aucun chemin absolu,
  aucun secret, aucune signature.
- `docs/packaging.md` (nouveau) : prérequis par OS, vérifications, usage des
  scripts, variables (`LIBCLANG_PATH`, `CPAL_ASIO_DIR`, variables de signature
  réservées non lues), commandes de signature Windows/macOS/Linux, notes de
  distribution, checklist release.
- `docs/phase-7-todo.md` (nouveau) : périmètre Phase 7, cases `[x]` pour le
  travail local automatisé, `[ ]` pour toute validation matérielle, OS,
  signature ou mesure réelle ; procédure de préflight et tableau de mesures.
- Hors périmètre, non modifiés par ce lot : `src/ui/*`, `Cargo.toml`,
  `Cargo.lock`, `.github/workflows/*`, `src/library/*`, `src/video.rs`,
  `tests/library.rs`, `tests/phase6.rs`, `tests/no_alloc.rs`,
  `docs/licences.md`, `docs/roadmap.md`, `docs/manual-tests.md`.

## Vérifications exécutées

- `cargo fmt --all -- --check` : OK.
- `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` :
  OK, code de sortie 0, 0 warning (`LIBCLANG_PATH` positionné vers le dossier
  `libclang.dll` de la machine pour `bindgen`/`signalsmith-stretch`).
- `cargo test --locked --features audio,ui --test diagnostics` : OK — 3 tests,
  0 échec.
- `cargo test --locked --features audio,ui --lib diagnostics` : OK — 4 tests,
  0 échec.
- `cargo test --locked --features audio,ui --lib audio::engine` : OK — 22
  tests, 0 échec.
- `cargo test --locked --lib diagnostics` (features par défaut) : OK — 4
  tests, 0 échec.
- `cargo check --locked --no-default-features` : OK (module diagnostics
  correctement exclu sans `audio`).
- Syntaxe des scripts : parse PowerShell OK ; `bash -n scripts/build-release.sh`
  (Git Bash) OK.
- `git diff --check` non concluant sur l'ensemble du working tree (d'autres
  lots en cours) ; les fichiers de ce lot ne contiennent pas d'espaces en fin
  de ligne.

## Points d'attention

- `known_latency_ms()` ne couvre que le dernier bloc rendu et le look-ahead du
  limiteur ; la latence du pilote/périphérique n'est pas exposée par cpal ici
  et reste à mesurer physiquement.
- `buffer_frames` reflète le dernier bloc reçu par `Engine::render`, pas
  nécessairement la taille de période configurée si le backend fractionne ou
  fusionne les callbacks.
- Le journal ne conserve pas d'horodatage ; l'UI devra horodater à la collecte
  si elle persiste les événements (hors périmètre UI).
- Aucun panneau UI ni persistance disque de la télémétrie ; seules l'API et la
  collecte côté handle/UI sont livrées.
- Les scripts n'ont pas été exécutés jusqu'à l'archive/signature dans ce lot :
  seul leur parsing a été vérifié. Le working tree étant partagé avec d'autres
  lots, `-AllowDirty`/`--allow-dirty` sera nécessaire tant que tout n'est pas
  commité.
- Signature Windows Authenticode, notarisation macOS, builds physiques des
  trois OS, test machine vierge et validation matérielle club restent `[ ]`
  dans `docs/phase-7-todo.md`.

## Règles absolues SPEC §2

- Callback audio : aucun ajout d'allocation, de lock, de log ou d'I/O ; deux
  stores atomiques `Relaxed` par `render` (taille de bloc, pads actifs).
- Limiteur brickwall master inchangé (-0.3 dBFS, look-ahead 1,5 ms).
- Aucune dépendance externe ajoutée (`Cargo.toml`/`Cargo.lock` intacts), donc
  aucun ADR requis.
- Aucun secret, aucune clé, aucun chemin absolu dans les scripts ou la doc.
- Validations non mesurées laissées `[ ]` ; tests automatisés distingués.
