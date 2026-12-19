# Revue — Phase 4.1 effets (moteur, DSP, UI minimale)

- **Date** : 2026-12-19
- **Phase** : Phase 4 — incrément 4.1 « Effets » (le reste de la Phase 4 est à venir)
- **Branche / base inspectée** : `V2`, changements non commités au-dessus de
  `169e2e57dde1499265b48d52ed51579494924fe3`
  (`feat(library): finaliser la phase 3 locale`, poussé, CI 8/8)
- **Périmètre inspecté** : `src/dsp/effects.rs` (nouveau), `src/dsp/mod.rs`,
  `src/audio/engine.rs`, `src/ui/app.rs`, `tests/no_alloc.rs`, `README.md`,
  `docs/{ARCHITECTURE,roadmap,manual-tests,phase-2-todo,phase-4-todo}.md`.
- **Spécification de référence** : `docs/SPEC-V2.md` §2 règles absolues 1 à 12
  (lignes 85–98) et Phase 4.1 ; `AGENTS.md`.
- **Non modifié** : `main` (`341929b62850c06c00ba14b35fd810848a1fd7ec`),
  `legacy/v1.2.1/`, `docs/SPEC-V2.md`, `Cargo.toml`/`Cargo.lock` (aucune
  dépendance ajoutée), limiteur brickwall et contrat temps réel existants.

## 1. Commandes exécutées et résultats

Environnement local : Windows, Rust stable, `LIBCLANG_PATH` vers libclang,
features `audio,ui`.

| Commande | Résultat |
| --- | --- |
| `cargo fmt --all -- --check` | OK, code 0 |
| `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` | OK, aucun avertissement |
| `cargo test --locked --all-targets --features audio,ui` | **162 verts**, 0 échec : 145 lib + 9 `decode` + 1 `hot_cues` + 2 `library` + 4 `no_alloc` + 1 `smoke` |
| `cargo test --locked --all-targets --no-default-features` | **75 verts**, 0 échec : 73 lib + 1 `hot_cues` + 1 `smoke` |
| `cargo test --locked --doc --features audio,ui` | OK, 0 test de documentation |
| `cargo build --locked --release --all-targets --features audio,ui` | OK (1 min 53 s) |
| `git diff --check` | OK (seuls les avertissements CRLF→LF Markdown habituels) |
| `git branch --show-current`, `git rev-parse main` | branche `V2`, `main` = `341929b6…` intact |

**Non exécuté localement (aucun résultat inventé)** : CI du présent commit avant
son push ; builds Linux/macOS, Miri et sanitizers sur ce commit (le job CI
`--no-default-features --features audio` couvre le moteur et les effets) ; toute
validation matérielle ou mesure CPU réelle ; VST3/AU, sampler, stems IA et mode
4 platines (non implémentés).

## 2. Verdict

**CONFORME pour l'incrément local automatisé 4.1 (effets internes), sous réserve
de la CI verte sur le commit poussé.** La Phase 4 n'est pas terminée : 4.2, 4.3,
4.4 et l'hôte VST3/AU restent à faire et sont consignés dans
`docs/phase-4-todo.md`.

- 15 effets internes (`EffectKind`) : Bypass, Filter, Noise, Jet, Space, Echo,
  Delay, Reverb, Flanger, Phaser, Bitcrusher, Gate, Roll, Spiral, Trans.
- `EffectChain<3>` par deck (×2) et par master : buffers et états alloués à la
  construction (`EffectSlot::new`), réutilisation sans allocation au rendu ;
  paramètres bornés (Qté/Mix 0..1), `sanitize` borne la sortie et neutralise
  NaN/Inf/denormals.
- Intégration moteur : les paramètres passent par des atomiques dans
  `EngineShared` (`set_deck_effect`/`set_master_effect` et getters associés) ;
  les effets du deck sont appliqués après EQ/filtre, le cue B est prélevé après
  les effets du deck, les effets master sont appliqués après mixage et **avant**
  le limiteur brickwall, toujours dernier. Aucun verrou, log, I/O ou allocation
  dans `Engine::render`.
- UI minimale : 3 combos + sliders Qté/Mix par deck et 3 slots master ; label de
  phase et texte d'aide mis à jour.
- Tests : DSP (bypass transparent, chaque effet borné/non silencieux, aller-retour
  d'index), moteur (paramètres bornés/visibles, effet actif audible avec limiteur
  toujours dernier), et `no_alloc`
  (`engine_render_with_active_effects_does_not_allocate`).
- Documentation : roadmap Phase 4 en cours, ARCHITECTURE (chaîne d'effets),
  README, `MT-P4-01` non exécuté dans `docs/manual-tests.md`, `docs/phase-4-todo.md`
  et report des points Phase 3 restants (dont licences duales) dans
  `docs/phase-2-todo.md` §5.

## 3. Points de vigilance / limites connues (non bloquants pour 4.1)

- **P4-F1** : VST3/AU sandboxé via JUCE non implémenté ; JUCE n'est pas sous
  licence MIT, un ADR et un choix de licence seraient nécessaires.
- **P4-F2** : les 15 effets sont des DSP internes simplifiés (filtres, retards,
  allpass, PRNG, gate/bitcrusher) ; aucun n'a été validé à l'écoute réelle, ni
  pour l'absence de clic/saturation en charge. Les tests automatisés vérifient
  seulement la non-silence, la borne [-8, 8] et la finitude.
- **P4-F3** : il n'y a pas de lissage anti-clic dédié sur les changements de
  type/Qté/Mix (lecture par bloc des atomiques) ; un changement brusque en
  lecture peut produire un transitoire. À vérifier et corriger si nécessaire lors
  de `MT-P4-01`.
- **P4-F4** : le CPU audio avec 3 effets/deck + 3 master actifs (< 5 % visé)
  n'est pas mesuré ; le test `no_alloc` prouve l'absence d'allocation, pas la
  charge CPU ni la stabilité sous xruns.
- **P4-F5** : les buffers de retard sont dimensionnés à la création
  (`MAX_DELAY_SAMPLES = 96 000`) ; le comportement sur des fréquences
  d'échantillonnage très élevées (> 64 kHz) réduit la durée maximale de retard
  réelle et reste à vérifier.
- **P4-F6** : sampler 16 pads × 8 banques (4.2), stems Demucs ONNX (4.3) et mode
  4 platines (4.4) ne sont pas implémentés ; aucun scénario manuel réel n'est
  coché.

## 4. Règles absolues (`docs/SPEC-V2.md` §2)

| # | Règle | État | Justification |
| --- | --- | --- | --- |
| 1 | Aucun traitement bloquant dans le thread audio | Conforme | Effets préalloués, paramètres par atomiques ; test `no_alloc` avec effets actifs : 0 allocation/désallocation dans le callback. |
| 2 | Thread audio = temps réel strict ; UI/DB/analyse/réseau séparés | Conforme | Seul du DSP préalloué est ajouté dans `Engine::render` ; aucun I/O, log, lock, SQLite ou réseau dans le callback. |
| 3 | Zéro dépassement Master, limiteur brickwall toujours actif | Conforme (auto) | Effets master appliqués avant `limiter.process` ; tests moteur vérifient le plafond après effets actifs ; limiteur inchangé, validation réelle à faire. |
| 4 | Pas de fuite mémoire, pas d'UB, sanitizers en CI | Conforme avec réserve | Aucun `unsafe` ajouté ; buffers préalloués et bornés ; sanitizers CI (`audio`) couvrent le moteur mais CI du commit à confirmer. |
| 5 | Chaque fonction publique est documentée | Conforme | `#![deny(missing_docs)]` respecté, clippy `-D warnings` vert. |
| 6 | Chaque module a ses tests unitaires | Conforme | Tests dans `dsp::effects` (3), tests moteur ajoutés, test `no_alloc`. |
| 7 | Aucune feature terminée sans test unitaire + intégration + scénario manuel | Conforme pour l'incrément 4.1 automatisé, réel non fait | Tests unitaires, tests moteur/intégration et `no_alloc` verts ; `MT-P4-01` rédigé dans `docs/manual-tests.md` avec statut non exécuté explicite. |
| 8 | Pas de dépendance externe sans ADR | Conforme | Aucune dépendance ni modification Cargo ajoutée ; ADR-009 à ADR-013 inchangés. |
| 9 | Pas de chemin hardcodé | Conforme | Aucun chemin ajouté ; uniquement des constantes DSP et appels existants. |
| 10 | Formatage automatique | Conforme | `cargo fmt --all -- --check` OK. |
| 11 | Commits conventionnels | Conforme | Commit prévu : `feat(dsp): ajouter les effets de deck et master` sur `V2`. |
| 12 | Chaque commit poussé doit avoir une CI verte | À confirmer après push | Base `169e2e5` : run `50465042977` 8/8 vert ; vérifier le run du présent commit après push. |

## 5. Validations réelles restant à faire (non cochées)

- Écoute réelle des 15 effets sur chaque deck et le master, absence de clic,
  saturation, drop ou xrun, vérification du limiteur dernier étage avec 3 effets
  master à 100 % wet et volume élevé (`MT-P4-01`).
- Mesure CPU audio avec 3 effets/deck + 3 master actifs (< 5 % visé) et
  robustesse aux changements/coupures de périphérique.
- Stabilité en charge prolongée, comportement aux fréquences d'échantillonnage
  élevées, lissage anti-clic éventuel.
- Stems IA (Demucs ONNX, SNR > 40 dB sur 30 s, ≥ 1× temps réel CPU), sampler,
  mode 4 platines et VST3/AU (non implémentés).
- Points Phase 3 restants dans `docs/phase-2-todo.md` §5 (import 10k < 2 min,
  DB < 500 Mo, ID3/pochettes réels, OAuth/API/yt-dlp réels, écoute automix,
  clé maîtresse trousseau OS, 60 FPS, multi-redémarrages) et audit/licences
  final (`r-efi`, `self_cell` : aucune GPL imposée, choix MIT/Apache à documenter).
- Validations matérielles Phase 1/2 (latence, xruns, ASIO/JACK, écoute).
