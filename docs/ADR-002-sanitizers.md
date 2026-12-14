# ADR-002 — Sanitizers et détection d'UB en Rust

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : agent de développement

## Contexte

La spécification impose des sanitizers (ASan, UBSan, TSan) en CI pour garantir l'absence de fuites, d'UB et de data races. La stack retenue est Rust, dont l'outillage diffère de C++.

## Décision

1. **AddressSanitizer (ASan)** : job CI Linux avec nightly, `RUSTFLAGS=-Zsanitizer=address` et `cargo test -Zbuild-std --target x86_64-unknown-linux-gnu`.
2. **ThreadSanitizer (TSan)** : même job, `-Zsanitizer=thread`, pour détecter les data races dès que des threads seront introduits.
3. **Miri** : job CI Linux nightly, `cargo miri test`, pour détecter l'UB que les sanitizers ne couvrent pas.
4. **UBSan** : `rustc` n'expose pas de sanitizer `undefined` équivalent à Clang. Les contrôles d'overflow (`-C overflow-checks=on` en debug, `debug-assertions`) et Miri couvrent les cas critiques. Cette limite est documentée ici et dans le rapport de CI.
5. Les jobs sanitizers/Miri sont séparés de la matrice 3 OS : ils s'exécutent sur Linux, où le support nightly est le plus fiable. Les 3 OS restent couverts par build/tests/clippy ; le format est vérifié sur Ubuntu.

## Conséquences

- CI plus lente mais plus fiable ; les jobs nightly peuvent casser lors d'une mise à jour de toolchain et doivent être corrigés dans le tour suivant.
- Les sanitizers ne remplacent pas les tests fonctionnels ; ils complètent la couverture.
- UBSan pourra être réintroduit si une partie C/C++ (FFI, VST3) est ajoutée plus tard.

## Références

- `docs/SPEC-V2.md` §2 et Phase 0
- Rust sanitizer documentation : `-Zsanitizer` (nightly)
- Miri : `cargo miri`
