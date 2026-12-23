# Revue avant push — Import bibliothèque : chemins collés et sélecteur interne

- **Date** : 2026-12-23
- **Branche** : `V2`
- **Base** : `8c367bc`

## Changements relus
- `src/ui/library_picker.rs` : sélecteur de fichiers audio/dossiers interne à egui/eframe basé sur `std::fs` (navigation parent/dossier, filtrage des extensions audio, sélection multiple, ajout des chemins sans doublon, erreurs de lecture lisibles).
- `src/ui/app.rs` : zone de saisie multiligne des chemins d'import (un fichier ou dossier par ligne, guillemets englobants reconnus, doublons ignorés), bouton « Parcourir… », fenêtre de sélection et fusion des chemins choisis avant import via le `BackgroundImporter` existant.
- `src/ui/mod.rs` : déclaration du module `library_picker`.
- `docs/manual-tests.md` : mise à jour de `MT-P3-02` et ajout du scénario `MT-P3-06` (collage multi-chemins et sélecteur), validations réelles laissées `[ ]`.
- `docs/ARCHITECTURE.md` : documentation de l'import multi-chemins et du sélecteur interne.

## Vérifications
- `cargo fmt --all -- --check` : OK.
- `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` : OK.
- `cargo test --locked --all-targets` : OK (274 tests lib dont 5 tests `ui::library_picker`, suites d'intégration sans échec).
- `cargo test --locked --no-default-features` : OK (75 tests lib, suites sans échec).
- `cargo test --locked --doc` : OK (0 échec).
- `cargo build --locked --release` : OK.
- Aucune dépendance externe ajoutée ; callback audio et moteur inchangés ; `main` intacte. CI à vérifier après push.

## Limites `[ ]`
- Validation visuelle/interactive réelle de la fenêtre de sélection et du collage de chemins dans l'application non exécutée.
- Import réel multi-chemins sur un corpus volumineux et dossiers système restreints non exécuté ; le cas dossier absent/illisible est couvert par test unitaire.
- Un chemin par ligne : les chemins contenant des retours à la ligne ne sont pas pris en charge (guillemets simples/doubles englobants retirés).
