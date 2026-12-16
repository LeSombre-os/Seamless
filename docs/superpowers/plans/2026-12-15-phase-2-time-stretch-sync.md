# Phase 2 — Time-stretch, Key Lock et Sync Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ajouter le time-stretch/Key Lock, le pitch ±12 demi-tons, le brake/start, le scratch cubique et le Sync Tempo/Phase sur les deux decks, sans allocation dans le callback audio.

**Architecture:** Un worker `stretch` par deck (Signalsmith Stretch, MIT) consomme le ring du décodeur et produit un ring de lecture ; le callback ne fait que lire. Un `PlaybackControl` atomique porte pitch, Key Lock, brake et correction de sync. Un contrôleur PI pur calcule la correction de phase ; le moteur choisit le master et applique le tempo effectif.

**Tech Stack:** Rust 1.95, `signalsmith-stretch 0.1.3` (MIT), `rtrb 0.4.1`, `rustfft 6.4.1`, cpal, egui.

**Spec:** `docs/superpowers/specs/2026-12-15-phase-2-time-stretch-sync-design.md`

## Global Constraints

- Branche `V2` uniquement ; jamais `main`, pas de force-push.
- Documentation, commentaires et commits en français ; identifiants en anglais.
- Callback audio : aucune allocation, aucun lock, aucune I/O, aucun log.
- Licence projet MIT : aucune dépendance GPL.
- `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked --all-targets`, `cargo build --locked --release --all-targets` avant push.
- Ne pas déclarer validés sans preuve : latence, xruns, corpus, 60 FPS, ASIO/JACK.
- Tests matériels Phase 1 reportés dans `docs/manual-tests.md` ; ne pas les cocher.

## Review Focus

- **Changement de pitch pendant la lecture** : un saut de `base_rate` ne doit pas produire de clic ni de dépassement ; le worker lisse la rampe.
- **Ring vide ou plein** : un underrun doit produire du silence et un compteur, jamais un panic ni une allocation.
- **Sync avec BPM erroné** : une erreur résiduelle de ±0,5 BPM ne doit pas dériver de plus de 1 ms en 60 s ; le terme intégral doit rester borné.
- **Master avec pitch** : le follower doit suivre le tempo effectif du master, pas son BPM nominal.
- **Scratch et reprise** : un scratch arrière puis un relâchement ne doit ni bloquer le décodeur ni laisser un trou non compté ; le crossfade doit éviter le clic.

---

### Task 1: ADR et dépendance Signalsmith Stretch

**Files:**
- Create: `docs/ADR-009-signalsmith-stretch.md`
- Modify: `Cargo.toml`
- Modify: `Cargo.lock`

**Interfaces:**
- Produces: dépendance `signalsmith-stretch = "0.1.3"` disponible sous la feature `audio`.

- [ ] **Step 1: Écrire l'ADR-009** (contexte GPL de RubberBand, décision MIT, build C++, worker hors callback, limites Miri).
- [ ] **Step 2: Ajouter la dépendance** dans `[dependencies]` avec `optional = true`, et l'ajouter à `audio = ["dep:cpal", "dep:symphonia", "dep:signalsmith-stretch"]`.
- [ ] **Step 3: Vérifier le build** : `cargo check --locked --no-default-features --features audio`.
- [ ] **Step 4: Commit** `feat(audio): ajouter Signalsmith Stretch pour le time-stretch`.

### Task 2: `PlaybackControl` pur

**Files:**
- Create: `src/deck/control.rs`
- Modify: `src/deck/mod.rs` (déclaration `pub mod control;`)
- Test: module `tests` dans `src/deck/control.rs`

**Interfaces:**
- Produces:
  - `pub struct PlaybackControl`
  - `pub fn set_pitch_semitones(&self, semitones: f32)`
  - `pub fn pitch_semitones(&self) -> f32`
  - `pub fn base_rate(&self) -> f32`
  - `pub fn set_sync_correction(&self, correction: f32)`
  - `pub fn sync_correction(&self) -> f32`
  - `pub fn target_rate(&self) -> f32`
  - `pub fn publish_rate(&self, rate: f32)`
  - `pub fn current_rate(&self) -> f32`
  - `pub fn set_key_lock(&self, enabled: bool)`, `key_lock()`
  - `pub fn set_scratch(&self, enabled: bool)`, `scratch()`
  - `pub fn request_seek(&self, frames: u64)`, `take_seek_request() -> Option<u64>`
  - `pub fn publish_position(&self, frames: u64)`, `position_frames() -> u64`

- [ ] **Step 1: Écrire les tests** : ±12 demi-tons → 0,5/2,0 ; clamp ±24 ; correction bornée ±0,02 ; `target_rate` = `base_rate * (1 + correction)` ; seek pris une seule fois.
- [ ] **Step 2: Lancer les tests et vérifier l'échec** (module absent).
- [ ] **Step 3: Implémenter `PlaybackControl`** avec `AtomicU32` (bits f32), `AtomicBool`, `AtomicU64` ; sentinelle `u64::MAX` pour l'absence de seek.
- [ ] **Step 4: Lancer les tests et vérifier le succès.**
- [ ] **Step 5: Commit** `feat(deck): ajouter le contrôle de lecture atomique`.

### Task 3: Contrôleur Sync PI pur

**Files:**
- Create: `src/deck/sync.rs`
- Modify: `src/deck/mod.rs`
- Test: module `tests` dans `src/deck/sync.rs`

**Interfaces:**
- Produces:
  - `pub fn phase_error(master_phase: f32, follower_phase: f32) -> f32` (résultat dans `[-0.5, 0.5[`)
  - `pub struct SyncController`
  - `pub fn new(kp: f32, ki: f32, max_correction: f32) -> Self`
  - `pub fn update(&mut self, error_beats: f32, dt_seconds: f32) -> f32`
  - `pub fn reset(&mut self)`

- [ ] **Step 1: Écrire les tests** : erreur de phase wrappée ; convergence 128 vs 124 BPM en 60 s avec erreur de BPM injectée ; sortie bornée ±0,02 ; reset.
- [ ] **Step 2: Lancer les tests et vérifier l'échec.**
- [ ] **Step 3: Implémenter le PI** : `integral += error * dt`, clamp intégrale, `correction = clamp(kp*error + ki*integral, -max, max)`.
- [ ] **Step 4: Lancer les tests et vérifier le succès.**
- [ ] **Step 5: Commit** `feat(deck): ajouter le contrôleur de sync PI`.

### Task 4: Worker Signalsmith Stretch

**Files:**
- Create: `src/audio/stretch.rs`
- Modify: `src/audio/mod.rs`
- Test: module `tests` dans `src/audio/stretch.rs`

**Interfaces:**
- Consumes: `PlaybackControl`, `rtrb::Consumer<f32>` source.
- Produces:
  - `pub struct StretchWorker`
  - `pub fn spawn(source: Consumer<f32>, sample_rate: u32, control: Arc<PlaybackControl>) -> Result<(Consumer<f32>, StretchWorker), StretchError>`
  - `StretchWorker::stop(self)` (join hors callback)

- [ ] **Step 1: Écrire le test de qualité** : sinusoïde 440 Hz, ratio 140/128, FFT sur la sortie après warm-up, fréquence dominante à 440 Hz ±5 cents ; Key Lock OFF ratio 1,1 → 484 Hz ±5 cents.
- [ ] **Step 2: Lancer le test et vérifier l'échec.**
- [ ] **Step 3: Implémenter le worker** : `Stretch::preset_default(2, sample_rate)`, blocs de 512 trames, buffers préalloués, ring de lecture, `set_transpose_factor`, publication `current_rate`, attente `park_timeout` hors callback.
- [ ] **Step 4: Lancer le test et vérifier le succès.**
- [ ] **Step 5: Ajouter le test sans allocation du callback avec un deck stretché** (le worker est hors mesure).
- [ ] **Step 6: Commit** `feat(audio): ajouter le worker de time-stretch`.

### Task 5: Seek décodeur et scratch

**Files:**
- Modify: `src/audio/decode.rs`
- Modify: `src/audio/stretch.rs`
- Test: `tests/decode.rs`, module `tests` dans `stretch.rs`

**Interfaces:**
- Consumes: `PlaybackControl::take_seek_request`.
- Produces: `DecoderHandle` inchangé côté deck ; le thread décodeur surveille les demandes de seek.

- [ ] **Step 1: Écrire le test de seek** : générer un WAV de 2 s, demander un seek à 1 s, vérifier que le flux reprend et que la position publiée progresse.
- [ ] **Step 2: Lancer le test et vérifier l'échec.**
- [ ] **Step 3: Implémenter le seek** : `format.seek` dans le thread décodeur, vidage du ring, reprise au taux cible.
- [ ] **Step 4: Écrire le test scratch** : historique 3 s, lecture arrière, relâchement, vérifier absence de discontinuité > seuil et reprise du flux.
- [ ] **Step 5: Implémenter l'historique et le crossfade** : ring de 3 s, interpolation Catmull-Rom, crossfade 5/10 ms.
- [ ] **Step 6: Lancer les tests et vérifier le succès.**
- [ ] **Step 7: Commit** `feat(audio): ajouter le seek et le scratch`.

### Task 6: Intégration Deck, Engine et UI

**Files:**
- Modify: `src/deck/mod.rs`
- Modify: `src/audio/engine.rs`
- Modify: `src/ui/app.rs`
- Modify: `src/analysis/mod.rs` (ajout `first_beat_seconds`)
- Modify: `src/analysis/stream.rs`
- Test: modules de tests concernés

**Interfaces:**
- Consumes: `PlaybackControl`, `StretchWorker`, `SyncController`.
- Produces:
  - `EngineCommand::SetTrackInfo { deck, bpm, first_beat_seconds }`
  - `EngineCommand::SetSync { enabled, master: Option<usize> }`
  - `EngineHandle::set_track_info`, `set_sync`, `set_master`, `set_pitch`, `set_key_lock`, `set_brake`
  - `Deck::set_track_info`, `beat_phase`, `playback_rate`

- [ ] **Step 1: Écrire les tests de Deck** : phase après 1 s à 120 BPM et rate 1,0 ; rate 1,1 ; `SetTrackInfo`.
- [ ] **Step 2: Lancer les tests et vérifier l'échec.**
- [ ] **Step 3: Implémenter Deck** : champs BPM/offset/phase, accumulation par bloc, contrôle attaché.
- [ ] **Step 4: Écrire les tests Engine** : sync 128/124 converge, master avec pitch, follower pitch ignoré, désactivation reset.
- [ ] **Step 5: Implémenter Engine** : master manuel/auto, PI, commandes, application des rates.
- [ ] **Step 6: Écrire les tests UI** (logique pure si possible) : pitch slider, Key Lock, Sync, master, brake.
- [ ] **Step 7: Implémenter l'UI** et brancher le worker dans `spawn_decoder`/`load_deck`.
- [ ] **Step 8: Lancer tous les tests et vérifier le succès.**
- [ ] **Step 9: Commit** `feat(audio): intégrer le time-stretch et le sync`.

### Task 7: Documentation, CI et clôture

**Files:**
- Modify: `README.md`, `docs/ARCHITECTURE.md`, `docs/roadmap.md`, `docs/manual-tests.md`
- Modify: `.github/workflows/ci.yml` si nécessaire
- Modify: `docs/reviews/` (rapport de revue)

- [ ] **Step 1: Documenter les limites** : latence du stretch, qualité, beatgrid non éditable, scratch, licence MIT.
- [ ] **Step 2: Ajouter les scénarios manuels Phase 2** (Key Lock, pitch, brake, scratch, sync, master).
- [ ] **Step 3: Lancer fmt, clippy (défaut, sans features, audio), tests, build release, coverage.**
- [ ] **Step 4: Revue `code-reviewer` et corrections.**
- [ ] **Step 5: Commit, push `V2`, CI verte.**
