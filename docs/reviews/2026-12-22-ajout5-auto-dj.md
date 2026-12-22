# Revue avant push — Ajout 5 (sauvegarde/restauration, thème clair) et conception Auto-DJ

- **Date** : 2026-12-22
- **Branche** : `V2`
- **Base** : `0adc560`

## Changements relus
- Préférences UI persistantes (`src/ui/preferences.rs`), thème clair/sombre (`src/ui/theme.rs`), sauvegarde/restauration portable (`src/ui/backup.rs`, `src/library/backup.rs`), mapping persistant (`src/controller/mapping.rs`), panneau « Préférences / Sauvegarde » (`src/ui/app.rs`), chemins configurables (`src/config.rs`), tests et docs MT-P7-04 / roadmap / architecture.
- Document de conception Auto-DJ : `docs/auto-dj-mode.md` (832 lignes, architecture, algorithmes, plan L0-L9, tests, risques et questions ouvertes).

## Vérifications
- `cargo fmt --all -- --check` : OK.
- `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` : OK.
- `cargo test --locked --all-targets` : OK (229 lib + suites intégration, 0 échec).
- Validations `--no-default-features` et `--doc` : OK (sous-agent).
- CI : à vérifier après push ; `main` intacte.

## Limites `[ ]`
- Validation visuelle réelle du thème clair et de MT-P7-04 dans l'application.
- Restauration réelle sur machine vierge/autre OS ; échec E/S en cours de restauration peut laisser un état partiellement restauré.
- Document Auto-DJ non compilé (conception seule) ; 15 questions ouvertes à trancher.