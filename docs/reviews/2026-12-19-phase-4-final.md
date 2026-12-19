# Revue avant push — Phase 4 finale (sampler, stems, 4 platines)

- **Date** : 2026-12-19
- **Branche** : `V2`
- **Base** : `dda0316` (Phase 4.1 effets)

## Changements relus

- `src/audio/sampler.rs` : 16 pads × 8 banques préalloués, One-shot/Loop/Gate,
  routage Master/Cue, gain/vélocité, sync BPM/phase, `process_block` sans
  allocation.
- `src/audio/stems.rs` : OLA Hann 2 s / overlap 0,5 s, 4 bus, séparateur abstrait
  + repli déterministe, `StemsMixer` EQ/filtre/gain et Stems EQ sans allocation.
- `src/audio/engine.rs` : `DECK_COUNT = 4`, cue configurable, sampler et Loop
  Recorder (`CaptureSource`) intégrés, anciens `Arc<SamplerSample>` retirés hors
  callback, limiteur master toujours dernier.
- `src/ui/app.rs` : vue Starter 2 / Pro 4, panneaux Sampler et Stems, volumes et
  cue 4 platines.
- `tests/no_alloc.rs` : sampler actif sans allocation/désallocation.
- Docs : ADR-014/015, `phase-4-todo.md`, `manual-tests.md` (MT-P4-02 à 04),
  roadmap, README, ARCHITECTURE, plan.

## Vérifications exécutées

- `cargo fmt --all -- --check` : OK.
- `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` : OK.
- `cargo test --locked --all-targets` (features par défaut) : OK (voir sortie CI
  locale/commit).
- `cargo test --locked --no-default-features` : OK.
- `cargo test --locked --doc` : OK.
- `cargo build --locked --release` : OK.
- `git diff --check` : OK (avertissements CRLF Markdown éventuels sans erreur).
- Tests ciblés : audio 62 verts dont sampler 7, stems 5, moteur 4 platines /
  sampler / capture / phase ; `no_alloc` 5 verts.

## Règles absolues SPEC §2

1. Branche `V2` uniquement, `main` intacte : respecté.
2. Aucun secret/chemin absolu/binaire lourd ajouté : respecté.
3. Callback sans allocation/désallocation : vérifié par `tests/no_alloc.rs`.
4. Limiteur brickwall master dernier : ordre du callback et tests dédiés.
5. Dépendances MIT / ADR : aucune nouvelle dépendance Rust en Phase 4 ;
   Demucs ONNX et VST3/AU documentés différés (ADR-014/015).
6. Documentation publique (`#![deny(missing_docs)]`) : OK.
7. Tests unitaires + intégration + scénarios manuels : ajoutés.
8. UI hors callback, pas de réseau au démarrage : inchangé.
9. SQLite/import hors callback : inchangé.
10. Aucune GPL imposée : inchangé.
11. Archives `legacy/v1.2.1/` intactes : inchangé.
12. CI verte avant push effectif : à vérifier après push.

## Limites et validations restantes `[ ]`

- Écoute réelle, absence de clic/saturation, CPU < 5 % (3 effets/deck + 3
  master) non mesurés sur matériel.
- Demucs v4 htdemucs ONNX Runtime non embarqué : SNR > 40 dB sur 30 s et ≥ 1×
  temps réel restent à valider (ADR-014).
- VST3/AU sandboxé différé (ADR-015, JUCE non MIT).
- Stabilité 4 platines 30 min non mesurée.
- Sampler : écoute matérielle et latence perçue non validées.

## Conclusion

Code local, tests automatisés et documentation cohérents avec la Phase 4
restante ; validations réelles laissées `[ ]`. Prêt pour commit et CI.
