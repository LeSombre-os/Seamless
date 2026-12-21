# Todo Phase 4 — Effets, Sampler, Stems IA, 4 platines

- **Date** : 2026-12-19
- **Branche** : `V2`
- **Référence** : `docs/SPEC-V2.md` Phase 4, `docs/roadmap.md`.
- **Règle** : ne jamais cocher une validation réelle (matériel, CPU, écoute, SNR)
  sans mesure effective. Les tests automatisés sont distingués des validations
  restantes.

## 1. 4.1 Effets — fait localement (automatisé)

- [x] `src/dsp/effects.rs` : 15 effets Sound Color FX (Filter, Noise, Jet, Space)
  et Beat FX BPM-sync (Echo, Delay, Reverb, Flanger, Phaser, Bitcrusher, Gate,
  Roll, Spiral, Trans), plus Bypass.
- [x] Chaîne de 3 slots par deck et 3 slots master (`EffectChain<3>`), dry/wet
  (Qté/Mix), buffers et états préalloués à la construction.
- [x] Intégration moteur sans allocation dans le callback : effets du deck après
  EQ/filtre, cue B après effets du deck, effets master après mixage et avant le
  limiteur brickwall (toujours dernier).
- [x] Paramètres atomiques par slot (`EngineHandle::set_deck_effect`,
  `set_master_effect`, getters associés), BPM rythmique depuis `track_bpm()`
  (120 BPM par défaut).
- [x] UI minimale : 3 combos + sliders Qté/Mix par deck et pour le master.
- [x] Tests : DSP (bypass transparent, chaque effet borné/non silencieux, index
  roundtrip), moteur (clamp/visibilité, effet actif, limiteur dernier) et
  `tests/no_alloc.rs` (`engine_render_with_active_effects_does_not_allocate`).

## 2. 4.1 Effets — validations réelles non exécutées

- [ ] **Écoute réelle des 15 effets** sur chaque deck et sur le master : effet
  audible avec Qté/Mix > 0, signal sec en Bypass/Mix 0, absence de clic,
  saturation, drop ou xrun (scénario `MT-P4-01` de `docs/manual-tests.md`).
- [ ] **Plafond brickwall** vérifié à l'écoute/enregistrement avec 3 effets
  master à 100 % wet et volume élevé : aucun dépassement au-delà de -0,3 dBFS,
  limiteur toujours dernier.
- [ ] **CPU audio < 5 %** avec 3 effets actifs par deck + 3 effets master actifs
  à 48 kHz et buffer réel, mesuré sur la machine de référence.
- [ ] **Robustesse périphérique** : changement/coupure de sortie pendant les
  effets, reprise propre, compteurs xruns/erreurs cohérents.
- [ ] **Stabilité en charge** : session prolongée avec effets actifs, absence de
  dérive/glitch (durée à préciser avec le test matériel).
- [ ] **VST3/AU sandboxé** : non implémenté ; choix de licence compatible MIT
  et ADR-015 requis (JUCE n'est pas MIT).

## 3. 4.2 Sampler — fait localement (automatisé)

- [x] 16 pads × 8 banques (128 pads) préalloués dans `src/audio/sampler.rs`,
  modes One-shot/Loop/Gate, vélocité, gain et routage Master/Cue.
- [x] Synchronisation BPM et alignement de phase au déclenchement ; boucle
  enveloppée, relâchement Gate avec rampe.
- [x] Loop Recorder deck/master → pad intégré au moteur (`CaptureSource`,
  `EngineHandle::start_sampler_capture`) sans allocation dans le callback.
- [x] UI : sélection de banque, mode, routage, sync, 16 pads, capture 2 s.
- [x] Tests unitaires sampler, tests moteur (routage, capture Deck/Master,
  phase) et `tests/no_alloc.rs` avec sampler actif.
- [ ] Validation réelle : déclenchement synchronisé à l'écoute sur matériel,
  latence perçue et absence de clic sur les 128 pads.

## 4. 4.3 Stems — pipeline local fait, Demucs ONNX différé

- [x] Pipeline OLA 2 s / overlap 0,5 s (`separate_stems_track`), 4 bus
  Vocals/Drums/Bass/Other et validation des buffers.
- [x] Trait `StemSeparator`, séparateur déterministe de repli
  (`BandSplitSeparator`), test de reconstruction identité SNR > 40 dB sur 3 s.
- [x] `StemsMixer` préalloué : gain, EQ 3 bandes, filtre bipolaire par stem et
  mode Stems EQ, sans allocation dans `process_stereo` ; panneau UI Stems.
- [ ] Intégration Demucs v4 `htdemucs` via ONNX Runtime : non embarquée
  (dépendance native, modèle Git LFS) — ADR-014.
- [ ] Validation réelle : séparation 30 s avec SNR > 40 dB, débit ≥ 1× temps
  réel CPU/GPU, écoute.

## 5. 4.4 Mode 4 platines — fait localement (automatisé)

- [x] Moteur généralisé à `DECK_COUNT = 4` (A/B/C/D) : volume, EQ, filtre,
  effets, underruns et track BPM par deck ; crossfader A/B inchangé, C/D mixés
  par volume, cue configurable (`set_cue_deck`).
- [x] UI vue Starter 2 / Pro 4, 4 panneaux de deck et volumes/cue dans le
  mixeur ; sync A/B conservée.
- [x] Tests moteur 4 platines (C audible, cue C, filtre/effet C, limiteur
  dernier) et `no_alloc`.
- [ ] Validation réelle : stabilité 30 min avec 4 platines en charge, écoute
  sans clic/xrun.

## 6. Critères d'acceptation Phase 4

- [x] Tests automatisés des effets, du chaînage et du limiteur dernier.
- [x] Absence d'allocation dans le callback avec effets et sampler actifs.
- [ ] 3 effets/deck + 3 master : CPU audio < 5 % mesuré sur matériel réel.
- [ ] Stems ≥ 1× temps réel CPU/GPU et SNR > 40 dB sur 30 s (Demucs réel).
- [x] Stems EQ fonctionnel (test automatisé du mixeur).
- [ ] 4 platines stables 30 min (matériel réel).
- [ ] CI verte sur le commit poussé (à vérifier après push).

## 7. Reporté des phases précédentes (voir `docs/phase-2-todo.md` §5)

- [ ] Import réel 10 000 fichiers (< 2 min, DB < 500 Mo), ID3/pochettes réels.
- [ ] OAuth Google/YouTube Music, API et `yt-dlp` réels ; protection de la clé
  maîtresse par trousseau OS.
- [ ] Écoute automix de 5 morceaux sans silence/clic, UI 60 FPS et
  glisser-déposer vers la bibliothèque.
- [x] Audit/licences final : `docs/licences.md` (projet MIT ; `r-efi 7.2.0` :
  choix MIT/Apache-2.0 ; `self_cell 1.3.0` : choix Apache-2.0 ; aucune GPL
  imposée ; `symphonia` MPL-2.0 et polices OFL documentées ; audit manuel
  `cargo metadata`, `cargo-deny`/`cargo-about` non installés).
- [ ] Validations matérielles Phase 1/2 (latence, xruns 10 min, ASIO/JACK,
  multi-redémarrages).
