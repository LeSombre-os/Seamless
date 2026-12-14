# Seamless V2

Logiciel de DJing professionnel, temps réel, local-first et multiplateforme (Windows, macOS, Linux).

> **Chantier V2 en cours.** La version stable v1.2.1 (Python/FastAPI) reste disponible sur `main` et est archivée dans [`legacy/v1.2.1/`](legacy/v1.2.1/) sur la branche `V2`.

## État

- **Phase 0 — Fondations** : squelette Rust, CI 3 OS, documentation et stratégie de dépôt.
- Les phases 1 à 6 sont décrites dans [`docs/roadmap.md`](docs/roadmap.md) et [`docs/SPEC-V2.md`](docs/SPEC-V2.md).

## Stack

- **Rust stable** (édition 2021)
- Cible : `cpal`, `rubberband`, `egui`/`wgpu`, `ort`, `rusqlite`, `midir`, `hidapi`
- CI : GitHub Actions, matrice Ubuntu / macOS / Windows, `rustfmt`, `clippy`, sanitizers

## Démarrage

```bash
cargo run
cargo test
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo build --release
```

## Documentation

- [`docs/SPEC-V2.md`](docs/SPEC-V2.md) — spécification complète
- [`docs/AUDIT-DEPOT.md`](docs/AUDIT-DEPOT.md) — audit de la v1.2.1
- [`docs/ADR-000-stack.md`](docs/ADR-000-stack.md) — choix Rust
- [`docs/ADR-001-strategie-depot.md`](docs/ADR-001-strategie-depot.md) — branche `V2`
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — architecture cible
- [`docs/roadmap.md`](docs/roadmap.md) — phases et critères d'acceptation
- [`docs/manual-tests.md`](docs/manual-tests.md) — scénarios manuels

## Licence

MIT — voir [`LICENSE`](LICENSE).
