# Phase 1 — Cœur audio, UI minimale et analyse : plan d'implémentation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Livrer un moteur audio Rust à deux platines, un mixage DSP complet avec limiteur, le décodage de fichiers, l'analyse BPM/tonalité/forme d'onde et une UI egui minimale, sans allocation dans le callback.

**Architecture:** Un crate unique avec des modules purs (`dsp`, `deck`, `analysis`) et des modules applicatifs gatés par la feature `app` (`audio`, `ui`). Le callback audio draine des commandes lock-free et rend deux decks dans des buffers préalloués ; le décodage et l'analyse vivent dans des threads séparés. `cpal` fournit deux streams de sortie master/cue, `rtrb` transporte l'audio et les commandes, `symphonia` décode, `rustfft` analyse et `eframe`/`egui` affiche.

**Tech Stack:** Rust 1.95, `cpal 0.18`, `symphonia 0.6`, `eframe 0.38` (Glow), `rtrb 0.4`, `rustfft 6.4`, `hound 3.5` (tests).

**Spec:** `docs/SPEC-V2.md` §1.1 à §1.5 et §2.

## Global Constraints

- Branche `V2` uniquement ; aucun push sur `main`, aucun force-push.
- Aucune allocation, aucun lock, aucun log, aucune I/O dans le callback audio.
- Limiteur brickwall master toujours actif : ceiling **-0,3 dBFS**, look-ahead **≥ 1,5 ms**.
- Chaque fonction publique est documentée en Rustdoc.
- Chaque module a ses tests unitaires avant intégration.
- Documentation, commentaires et commits en français ; identifiants en anglais.
- Aucune dépendance sans ADR ; ADR-003 à ADR-008 couvrent cpal, symphonia, eframe, rtrb, rustfft et hound.
- CI verte sur le commit poussé avant toute nouvelle étape.
- `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`, `cargo build --release`.
- ASIO n'est pas compilé par défaut : `--all-features` exige le SDK Steinberg. Les features par défaut sont la référence CI.

## Review Focus

- **Saturation du ring buffer** : une platine qui produit plus vite que le callback doit compter un underrun et remplir de silence, jamais bloquer ni allouer.
- **Dépassement du limiteur** : un signal à gain maximal, un impulse ou une sinusoïde ne doit jamais dépasser le ceiling, même pendant l'attaque.
- **Fichier corrompu ou format inconnu** : le chargement doit retourner une erreur affichable et laisser l'application utilisable.
- **Périphérique absent ou format non f32** : le démarrage de la sortie doit échouer proprement, sans panique ni log dans le callback.
- **Changement de backend ou de piste en cours de lecture** : les anciens streams/décodeurs doivent être arrêtés sans interblocage ; un court reliquat d'ancien audio dans le ring est un `shortcut` connu de la Phase 1.

---

### Task 1 : Dépendances, features et MSRV

**Files:**
- Modify: `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`
- Modify: `src/lib.rs`

**Interfaces:**
- Produces: feature `app` (défaut), features `asio` et `jack` ; modules `dsp`, `deck`, `analysis`, `audio`, `ui`.

- [x] **Step 1: Déclarer les dépendances et les features**

`cpal 0.18.2`, `symphonia 0.6.1` (`all`), `eframe 0.38.0` (`default-features = false`, `glow`, `default_fonts`, `wayland`, `x11`) en optionnels ; `rtrb 0.4.1`, `rustfft 6.4.1` ; `hound 3.5.1` en dev. `rust-version = "1.95"`.

- [x] **Step 2: Exposer les modules**

`pub mod dsp; pub mod deck; pub mod analysis;` et, sous `#[cfg(feature = "app")]`, `pub mod audio; pub mod ui;`.

- [x] **Step 3: Vérifier**

Run: `cargo check --all-targets`
Expected: compilation OK.

---

### Task 2 : DSP de base

**Files:**
- Create: `src/dsp/mod.rs`, `src/dsp/biquad.rs`, `src/dsp/eq.rs`, `src/dsp/filter.rs`, `src/dsp/crossfader.rs`, `src/dsp/limiter.rs`, `src/dsp/meter.rs`

**Interfaces:**
- Produces: `Biquad`, `BiquadCoefficients::{identity, lowpass, highpass}`, `EqBand`, `ThreeBandEq::{new, set_gain_db, gain, reset, process_stereo}`, `BipolarFilter::{new, set_knob, set_resonance, process_stereo, reset}`, `CrossfaderCurve::{Smooth, Scratch, Dip}`, `gains(curve, position)`, `Limiter::{new, latency_frames, current_gain, reset, process}`, `Meter::{new, push_stereo, peak, rms, reset}`, `CEILING_DBFS`.

- [x] **Step 1: Écrire les tests DSP**

EQ kills < 0,01/0,03 RMS, unité à 0 dB, crossfader égal-puissance et Dip, filtre bypass/LPF/HPF, limiteur sous -0,3 dBFS sur impulse et sinusoïde 4×, latence 72 frames à 48 kHz, meters decay.

- [x] **Step 2: Vérifier l'échec initial**

Run: `cargo test --no-default-features --lib`
Expected: échec de compilation avant les implémentations.

- [x] **Step 3: Implémenter**

Biquad RBJ en forme directe II transposée ; EQ LR4 250 Hz/4 kHz avec mid reconstruit ; filtre bipolaire LPF 20 kHz→200 Hz / HPF 20 Hz→10 kHz avec Q 0,707→6,707 ; limiteur à lignes de délai et minimum glissant sur le look-ahead, release 50 ms borné par la cible ; meters peak 300 ms / RMS 100 ms.

- [x] **Step 4: Vérifier**

Run: `cargo test --no-default-features --lib`
Expected: tests DSP verts.

---

### Task 3 : Analyse BPM, tonalité et forme d'onde

**Files:**
- Create: `src/analysis/mod.rs`, `src/analysis/bpm.rs`, `src/analysis/key.rs`, `src/analysis/waveform.rs`

**Interfaces:**
- Produces: `AnalysisResult { bpm, key, energy, beatgrid, waveform, duration_seconds }`, `analyze_mono`, `downmix_interleaved`, `estimate_bpm`, `estimate_key`, `MusicalKey::{name, camelot}`, `compute_waveform`, `WaveformPeak`.

- [x] **Step 1: Écrire les tests synthétiques**

Clics 128 BPM et 90 BPM à ±0,5 ; silence sans BPM ; accords de do majeur et la mineur ; Camelot 8B/8A ; énergie ; beatgrid 120 BPM ; forme d'onde normalisée.

- [x] **Step 2: Vérifier l'échec initial**

Run: `cargo test --no-default-features --lib analysis`
Expected: échec avant implémentation.

- [x] **Step 3: Implémenter**

FFT 1024/hop 512 et flux spectral pour l'autocorrélation BPM ; FFT 4096/hop 2048 et chromagramme 50–5000 Hz avec profils Krumhansl-Schmuckler ; énergie RMS -60..0 dBFS → 0..100 ; waveform 2048 pics avec énergies low/mid/high normalisées.

- [x] **Step 4: Vérifier**

Run: `cargo test --no-default-features --lib analysis`
Expected: tests verts.

---

### Task 4 : Platine et ring buffer

**Files:**
- Create: `src/deck/mod.rs`

**Interfaces:**
- Produces: `Deck::{new, attach, play, pause, stop, state, set_volume, volume, set_pitch_percent, pitch_percent, set_loop_enabled, loop_enabled, underruns, seek, seek_seconds, buffered_samples, render}`, `PlaybackState`.

- [x] **Step 1: Écrire les tests**

Attache/rendu de deux frames, silence sans source, underrun compté, pause, volume borné.

- [x] **Step 2: Vérifier l'échec initial**

Run: `cargo test --no-default-features --lib deck`
Expected: échec avant implémentation.

- [x] **Step 3: Implémenter**

Consommateur `rtrb` optionnel, rendu entrelacé stéréo sans allocation, remplissage de zéros et compteur d'underruns ; pitch, boucle et seek documentés comme placeholders.

- [x] **Step 4: Vérifier**

Run: `cargo test --no-default-features --lib deck`
Expected: tests verts.

---

### Task 5 : Moteur de mixage

**Files:**
- Create: `src/audio/engine.rs`

**Interfaces:**
- Produces: `Engine::new`, `Engine::render`, `EngineHandle`, `EngineShared`, `EngineCommand`, `CommandError`, `MeterSnapshot`.

- [x] **Step 1: Écrire les tests**

Deck A seul audible au crossfader 0, silence au centre sans source, master sous le ceiling, cue vide ; test d'intégration `tests/no_alloc.rs` avec allocateur compteur sur 1000 rendus de 512 samples.

- [x] **Step 2: Vérifier l'échec initial**

Run: `cargo test --all-targets engine`
Expected: échec avant implémentation.

- [x] **Step 3: Implémenter**

Ring de commandes 64, buffers scratch préalloués 2048, paramètres atomiques, EQ/filtre par deck, cue = deck B pré-crossfader, limiteur toujours actif, meters master/cue, xruns atomiques. Aucune allocation après `Engine::new`.

- [x] **Step 4: Vérifier**

Run: `cargo test --test no_alloc --all-targets`
Expected: zéro allocation, test vert.

---

### Task 6 : Décodage et thread de lecture

**Files:**
- Create: `src/audio/decode.rs`, `src/audio/mod.rs`
- Create: `tests/decode.rs`

**Interfaces:**
- Produces: `decode_file(path, target_rate) -> Result<DecodedAudio, DecodeError>`, `spawn_decoder(path, target_rate, capacity) -> Result<DecoderHandle, DecodeError>`, `DecoderHandle::{take_consumer, stop}`, `DecodedAudio`, `DecodeError`, `LinearResampler`.

- [x] **Step 1: Écrire les tests**

WAV 48 kHz stéréo 0,5 s décodé avec le bon taux, la bonne durée et le bon nombre d'échantillons ; fichier absent en erreur ; rééchantillonnage same-rate et upsampling avec le bon nombre de frames.

- [x] **Step 2: Vérifier l'échec initial**

Run: `cargo test --test decode`
Expected: échec avant implémentation.

- [x] **Step 3: Implémenter**

Probe/décodeur Symphonia déplacés dans `seamless-decode`, conversion stéréo f32, resampler linéaire à état, écriture `rtrb` avec attente 2 ms et vérification des commandes d'arrêt, aucune allocation dans le callback.

- [x] **Step 4: Vérifier**

Run: `cargo test --test decode`
Expected: test vert.

---

### Task 7 : Backend cpal master/cue

**Files:**
- Create: `src/audio/backend.rs`

**Interfaces:**
- Produces: `BackendKind`, `AudioError`, `AudioOutput`, `available_backends`, `list_output_devices`, `default_sample_rate`, `start_output`.

- [x] **Step 1: Écrire les tests**

Aller-retour des noms de backends, backend inconnu → `Default`.

- [x] **Step 2: Vérifier l'échec initial**

Run: `cargo test --all-targets backend`
Expected: échec avant implémentation.

- [x] **Step 3: Implémenter**

Sélection du host `cpal`, deux streams de sortie, master f32 avec 1/2/>2 canaux, cue f32 stéréo au même taux, ring cue 16384, buffers de callback préalloués 8192×2, compteur d'xruns atomique, aucun log dans le callback, features ASIO/JACK optionnelles.

- [x] **Step 4: Vérifier**

Run: `cargo test --all-targets backend`
Expected: tests verts.

---

### Task 8 : Interface egui

**Files:**
- Create: `src/ui/mod.rs`, `src/ui/app.rs`, `src/ui/waveform.rs`
- Modify: `src/main.rs`, `src/lib.rs`

**Interfaces:**
- Produces: `ui::run()`, `SeamlessApp`, `waveform::draw`.

- [x] **Step 1: Écrire le test de fumée**

`tests/smoke.rs` vérifie la version du crate ; la vérification visuelle de l'UI reste un scénario manuel.

- [x] **Step 2: Vérifier l'échec initial**

Run: `cargo check --all-targets`
Expected: échec avant les fichiers UI.

- [x] **Step 3: Implémenter**

Fenêtre 1200×800, thème sombre, deux panneaux deck, waveform cliquable, BPM/tonalité/énergie, Play/Pause/Stop/Cue, pitch placeholder, EQ/filtre/résonance, crossfader/courbe/Thru/master, sélection backend/périphériques, glisser-déposer, analyse en thread, FPS/xruns.

- [x] **Step 4: Vérifier**

Run: `cargo check --all-targets && cargo run`
Expected: fenêtre affichée, aucun panic au démarrage.

---

### Task 9 : CI, documentation et revue

**Files:**
- Modify: `.github/workflows/ci.yml`
- Modify: `README.md`, `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/roadmap.md`, `docs/manual-tests.md`
- Create: `docs/superpowers/plans/2026-12-14-phase-1-audio-core.md`, `docs/reviews/2026-12-15-phase-1.md`, `docs/reviews/2026-12-15-phase-1-followup.md`

- [x] **Step 1: Adapter la CI**

Installer les dépendances Linux graphiques/audio ; timeouts 30 min ; clippy/test/build avec features par défaut ; sanitizers avec `--no-default-features --features audio` ; Miri avec `--no-default-features` (FFI cpal/eframe).

- [x] **Step 2: Documenter les ADR**

ADR-003 cpal, ADR-004 symphonia, ADR-005 eframe, ADR-006 rtrb, ADR-007 rustfft, ADR-008 hound.

- [x] **Step 3: Mettre à jour la documentation utilisateur**

README, AGENTS, ARCHITECTURE, roadmap et scénarios manuels Phase 1, avec les limites honnêtes (hardware, latence, corpus, 60 FPS, ASIO).

- [x] **Step 4: Revue avant push**

Lancer le `code-reviewer`, écrire `docs/reviews/2026-12-15-phase-1.md`, corriger les findings, relancer les vérifications. Revue de suivi dans `docs/reviews/2026-12-15-phase-1-followup.md` : verdict approuvé pour push.

- [x] **Step 5: Vérifier et pousser**

Run: `cargo fmt --all -- --check`, clippy, tests (défaut / sans features / audio), build release : verts. Commits poussés sur `V2` : `c0fd12a` (phase 1), `a411415` (Miri ciblé), `b8b9467` (YAML Miri). CI finale **8/8 verte** sur `b8b9467` (run `49640231246`).
