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
- [ ] **VST3/AU sandboxé** : non implémenté ; nécessite un ADR et un choix de
  licence compatible avec la règle MIT (JUCE n'est pas MIT).

## 3. 4.2 Sampler — non implémenté

- [ ] 16 pads × 8 banques, modes one-shot/loop/gate.
- [ ] Routage Master + Cue, synchronisation BPM/phase, loop recorder deck → pad.
- [ ] Tests unitaires + intégration + scénario manuel dédié.

## 4. 4.3 Stems IA — non implémenté

- [ ] Intégration Demucs v4 `htdemucs` via ONNX Runtime (dépendance externe et
  modèles à documenter par ADR, modèles lourds via Git LFS).
- [ ] Fenêtre 2 s / overlap 0,5 s, 4 bus Vocals/Drums/Bass/Other, GPU sinon CPU
  ≥ 1× temps réel.
- [ ] EQ/filtre/volume par stem et Stems EQ.
- [ ] Validation réelle : séparation 30 s avec SNR > 40 dB, débit ≥ 1× temps
  réel CPU, écoute.

## 5. 4.4 Mode 4 platines — non implémenté

- [ ] Vue Pro 4 platines, EQ/filtres par deck, mixage et routage associés.
- [ ] Tests et validation réelle : stabilité 30 min avec 4 platines.

## 6. Critères d'acceptation Phase 4

- [x] Tests automatisés des effets, du chaînage et du limiteur dernier.
- [x] Absence d'allocation dans le callback avec effets actifs (test `no_alloc`).
- [ ] 3 effets/deck + 3 master : CPU audio < 5 % mesuré sur matériel réel.
- [ ] Stems ≥ 1× temps réel CPU et SNR > 40 dB sur 30 s.
- [ ] Stems EQ fonctionnel.
- [ ] 4 platines stables 30 min.
- [ ] CI verte sur le commit poussé (à vérifier après push).

## 7. Reporté des phases précédentes (voir `docs/phase-2-todo.md` §5)

- [ ] Import réel 10 000 fichiers (< 2 min, DB < 500 Mo), ID3/pochettes réels.
- [ ] OAuth Google/YouTube Music, API et `yt-dlp` réels ; protection de la clé
  maîtresse par trousseau OS.
- [ ] Écoute automix de 5 morceaux sans silence/clic, UI 60 FPS et
  glisser-déposer vers la bibliothèque.
- [ ] Audit/licences final : `r-efi 7.2.0` (MIT OR Apache-2.0 OR
  LGPL-2.1-or-later) et `self_cell 1.3.0` (Apache-2.0 OR GPL-2.0-only) — aucune
  GPL imposée, mais choix explicite MIT/Apache-2.0 et Apache-2.0 à documenter.
- [ ] Validations matérielles Phase 1/2 (latence, xruns 10 min, ASIO/JACK,
  multi-redémarrages).
