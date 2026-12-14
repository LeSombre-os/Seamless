# Plan d'implémentation — Phase 0 : amorçage Rust V2

> **Pour les agents d'exécution :** SOUS-COMPÉTENCE REQUISE : utiliser `superpowers:subagent-driven-development` (recommandé) ou `superpowers:executing-plans` pour exécuter ce plan tâche par tâche. Les étapes utilisent des cases `- [ ]` pour le suivi.

**Objectif :** Livrer un squelette Rust compilant, testé et documenté sur la branche `V2`, avec CI verte sur Ubuntu, macOS et Windows, sans aucune feature métier.

**Architecture :** Un crate Rust unique `seamless` pour la Phase 0 (`src/lib.rs`, `src/main.rs`), plus un test d'intégration. Les modules audio/UI/bibliothèque seront ajoutés phase par phase. La v1.2.1 Python est archivée dans `legacy/v1.2.1/` et `main` reste intacte.

**Pile technique :** Rust stable, `cargo fmt`, `clippy`, GitHub Actions, sanitizers nightly (ASan/TSan), Miri.

**Spécification :** `docs/SPEC-V2.md` (§0, §1, §2, Phase 0)

## Contraintes globales

- Documentation, commentaires et commits en français ; identifiants en anglais.
- Aucune allocation, aucun lock, aucun log, aucune I/O dans le thread audio (règle anticipée pour les phases suivantes).
- `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-targets --all-features` doivent passer.
- CI verte sur Ubuntu, macOS et Windows avant tout nouveau commit.
- Aucun secret, `.env`, binaire de build ou modèle lourd dans le dépôt.
- Aucun push direct sur `main` ; tout le travail va sur `V2`.

## Points de revue

- **Le binaire doit démarrer sans dépendance externe** : `cargo run` affiche `Seamless v0.1.0` sur une machine vierge avec Rust stable.
- **La CI ne doit pas être fragile** : les jobs sanitizers/Miri ne doivent pas bloquer les 3 OS si un outil nightly est indisponible ; ils restent des jobs séparés et doivent être verts sur Linux.
- **L'archive legacy ne doit pas être modifiée** : `legacy/v1.2.1/` est une copie de référence, pas une cible de développement.
- **Aucun fichier de build ne doit être commité** : `target/`, `.env`, `data/`, `downloads/` sont ignorés.
- **Le dépôt doit rester propre** : pas de `TODO` non lié, pas de chemin absolu, pas de secret.

---

### Tâche 1 : Branche V2 et archive legacy

**Fichiers :**
- Créer : `legacy/v1.2.1/` (copie de la v1.2.1)
- Créer : `legacy/README.md`
- Modifier : racine du dépôt (déplacement des fichiers v1.2.1)

**Interfaces :**
- Consomme : dépôt `main` à `341929b`.
- Produit : branche `V2`, arborescence legacy stable.

- [x] **Étape 1 : Créer la branche `V2` depuis `main`**
- [x] **Étape 2 : Déplacer `app/`, `tests/`, `docs/`, scripts et requirements dans `legacy/v1.2.1/`**
- [x] **Étape 3 : Ajouter `legacy/README.md`**
- [x] **Étape 4 : Vérifier que `main` n'a pas bougé et que `legacy/v1.2.1/` contient la v1.2.1**

### Tâche 2 : Squelette Rust

**Fichiers :**
- Créer : `Cargo.toml`
- Créer : `rust-toolchain.toml`
- Créer : `rustfmt.toml`
- Créer : `src/lib.rs`
- Créer : `src/main.rs`
- Créer : `tests/smoke.rs`

**Interfaces :**
- Consomme : rien.
- Produit : `seamless::VERSION: &str`, `seamless::product_name() -> &'static str`, binaire `seamless`.

- [x] **Étape 1 : Écrire `Cargo.toml` (package `seamless`, édition 2021, aucune dépendance)**
- [x] **Étape 2 : Écrire `src/lib.rs` avec `VERSION` et `product_name()` + tests unitaires**
- [x] **Étape 3 : Écrire `src/main.rs` qui affiche `Seamless v<version>`**
- [x] **Étape 4 : Écrire `tests/smoke.rs` qui vérifie la version**
- [x] **Étape 5 : Lancer `cargo test` et vérifier que les tests passent**

### Tâche 3 : Outillage et CI

**Fichiers :**
- Créer : `.github/workflows/ci.yml`
- Créer : `.gitignore`
- Créer : `.gitattributes`
- Créer : `docs/ADR-002-sanitizers.md`

**Interfaces :**
- Consomme : `Cargo.toml`, `Cargo.lock`.
- Produit : CI 3 OS, format, clippy, tests, build release, sanitizers, Miri.

- [x] **Étape 1 : Écrire `docs/ADR-002-sanitizers.md` (ASan/TSan/Miri, UBSan non exposé par rustc)**
- [x] **Étape 2 : Écrire `.github/workflows/ci.yml` (matrice 3 OS + sanitizers + Miri)**
- [x] **Étape 3 : Écrire `.gitignore` et `.gitattributes` (LFS ONNX)**
- [x] **Étape 4 : Vérifier le YAML et les motifs d'ignore**

### Tâche 4 : Documentation et revue

**Fichiers :**
- Créer : `docs/AUDIT-DEPOT.md`
- Créer : `docs/manual-tests.md`
- Créer : `docs/reviews/2026-12-14-phase-0.md`
- Modifier : `README.md`, `AGENTS.md`

**Interfaces :**
- Consomme : audit de la v1.2.1, ADR, architecture.
- Produit : documentation de phase et rapport de revue.

- [x] **Étape 1 : Rédiger `docs/AUDIT-DEPOT.md`**
- [x] **Étape 2 : Rédiger `docs/manual-tests.md`**
- [x] **Étape 3 : Relire le diff complet et écrire `docs/reviews/2026-12-14-phase-0.md`**
- [x] **Étape 4 : Corriger les findings bloquants avant push et faire confirmer les corrections**

### Tâche 5 : Vérification locale et push

**Fichiers :**
- Modifier : `Cargo.lock` (généré)
- Créer : `docs/reviews/2026-12-14-phase-0.md`

- [x] **Étape 1 : `cargo fmt --all -- --check`**
- [x] **Étape 2 : `cargo clippy --all-targets --all-features -- -D warnings`**
- [x] **Étape 3 : `cargo test --all-targets --all-features`**
- [x] **Étape 4 : `cargo build --release`**
- [x] **Étape 5 : `git status` + `git diff --stat` ; vérifier qu'aucun secret/binaire n'est inclus**
- [ ] **Étape 6 : Commit `chore: initialisation du projet Rust V2`**
- [ ] **Étape 7 : `git push -u origin V2`**
- [ ] **Étape 8 : Attendre la CI GitHub et corriger si rouge**
