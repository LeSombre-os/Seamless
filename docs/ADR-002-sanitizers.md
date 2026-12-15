# ADR-002 — Sanitizers et détection d'UB en Rust

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : agent de développement

## Contexte

La spécification impose des sanitizers (ASan, UBSan, TSan) en CI pour garantir l'absence de fuites, d'UB et de data races. La stack retenue est Rust, dont l'outillage diffère de C++.

## Décision

1. **AddressSanitizer (ASan)** : job CI Linux avec nightly, `RUSTFLAGS=-Zsanitizer=address` et `cargo test -Zbuild-std --target x86_64-unknown-linux-gnu --no-default-features --features audio`, pour couvrir le moteur, le décodage et les callbacks sans l'UI.
2. **ThreadSanitizer (TSan)** : même job, `-Zsanitizer=thread`, pour détecter les data races dans les threads de décodage, les ring buffers et le moteur.
3. **Miri** : job CI Linux nightly, `cargo miri test --no-default-features --lib deck::` puis `--lib dsp::biquad::`, pour détecter l'UB des ring buffers et des filtres. Les FFT d'analyse et les longues boucles DSP sont exclues du périmètre Miri (trop lentes : timeout de 45 min). cpal et eframe reposent sur des FFI non supportées par Miri ; cette limite est assumée et documentée.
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
