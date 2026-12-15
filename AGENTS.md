# AGENTS.md — Seamless V2

Logiciel de DJing professionnel en Rust, temps réel, local-first, Windows/macOS/Linux.

## Branche et dépôt

- Développement sur la branche `V2` uniquement. `main` reste la v1.2.1 stable.
- Aucun push direct sur `main`, aucun `git push --force` sans confirmation écrite.
- La v1.2.1 est archivée dans `legacy/v1.2.1/` pour référence ; ne pas la modifier sans demande explicite.
- Chaque commit poussé doit avoir une CI verte.

## Règles audio temps réel

- Thread audio strict : aucune allocation, aucun `malloc`, aucun lock, aucun log, aucune I/O, aucun appel système.
- Communication UI/audio par ring buffers lock-free (`rtrb` ou équivalent).
- Limiteur brickwall master toujours actif : ceiling -0.3 dBFS, look-ahead ≥ 1.5 ms.
- UI, base de données, analyse, IA et réseau dans des threads séparés à priorité plus basse.
- Aucun drop audio, aucune allocation dans le callback.

## Qualité

- `-D warnings` : `cargo clippy --all-targets -- -D warnings`.
- Format : `cargo fmt --all -- --check`.
- Tests : `cargo test --all-targets`.
- ASIO n'est pas compilé par défaut : `--all-features` exige le SDK Steinberg (`CPAL_ASIO_DIR`). La CI teste les features par défaut ; ASIO reste une validation manuelle.
- Chaque fonction publique est documentée en Rustdoc.
- Chaque module a ses tests unitaires avant intégration.
- Documentation, commentaires et commits en français ; identifiants en anglais.
- Commits conventionnels : `feat(audio): ...`, `fix(ui): ...`, `test(dsp): ...`, `docs: ...`, `chore: ...`.
- Aucune feature sans test unitaire + test d'intégration + scénario dans `docs/manual-tests.md`.
- Aucune dépendance externe sans ADR dans `docs/ADR-XXX-*.md`.
- Aucun chemin absolu : utiliser les répertoires standard de l'OS.
- Aucun secret, `.env` ou binaire lourd dans git ; modèles ONNX via Git LFS.

## Vérification avant push

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release
```

Relire le diff, vérifier les 12 règles absolues de `docs/SPEC-V2.md`, puis produire un rapport dans `docs/reviews/`.
