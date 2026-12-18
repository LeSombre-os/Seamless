# Revue — Phase 3, socle SQLite versionné

- **Date** : 2026-12-18
- **Phase** : Phase 3 — Bibliothèque, YouTube Music, Automix (premier incrément)
- **Branche / base inspectée** : `V2`, changements non commités au-dessus de `bc6b261` (`feat(ui): afficher la latence du stretch et l'état de sync`)
- **Périmètre inspecté** : `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/library/mod.rs`, `tests/library.rs`, `docs/ADR-010-sqlite.md`, `docs/ARCHITECTURE.md`, `docs/roadmap.md`, `docs/manual-tests.md`, `docs/phase-2-todo.md`, `README.md`.
- **Spécification de référence** : `docs/SPEC-V2.md` §2 règles absolues 1 à 12 (lignes 85–98), Phase 3 (bibliothèque SQLite versionnée, migrations, import/automix/YouTube à venir) ; `AGENTS.md`.
- **Non modifié** : `main`, `legacy/v1.2.1/`, code audio/DSP, UI et `docs/SPEC-V2.md`.

## 1. Commandes exécutées et résultats

Environnement local : Windows, Rust stable, `LIBCLANG_PATH` pointant vers libclang, feature `audio,ui` (qui active `library` via `ui`).

| Commande | Résultat |
| --- | --- |
| `cargo fmt --all -- --check` | OK |
| `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` | OK, aucun avertissement |
| `cargo test --locked --all-targets --features audio,ui` | **130 verts** : 115 lib + 9 `decode` + 1 `hot_cues` + 1 `library` + 3 `no_alloc` + 1 `smoke`, 0 échec |
| `cargo test --locked --all-targets --no-default-features` | **71 verts** : 69 lib + 1 `hot_cues` + 1 `smoke`, 0 échec ; module `library` et `rusqlite` exclus comme prévu |
| `cargo build --locked --release --all-targets --features audio,ui` | OK (compilation de `libsqlite3-sys`/`rusqlite` `bundled`) |
| `git diff --check` | OK (seuls les avertissements CRLF→LF Markdown habituels) |
| `git status`, `git branch --show-current`, `git rev-parse main` | branche `V2`, `main` = `341929b62850c06c00ba14b35fd810848a1fd7ec`, `main` intact |
| CI du commit de base `bc6b261` (run `50383789009`) | **success 8/8 jobs** (avant ce commit) |

**Non exécuté localement (aucun résultat inventé)** : CI du présent commit avant son push ; builds Linux/macOS, Miri et sanitizers (couverts par la CI, `library` désactivée en `--no-default-features`) ; toute validation matérielle Phase 1/2 ; branchement UI SQLite, migration du TSV, import massif, crates/playlists, automix et YouTube Music (non implémentés dans cet incrément).

## 2. Verdict

**CONFORME pour le socle SQLite versionné, sous réserve de la CI verte sur le commit poussé.**

- Migration v1 transactionnelle et idempotente sous `PRAGMA user_version`, refus des versions de schéma plus récentes (`SchemaTooRecent`).
- Tables Phase 3 créées : `tracks`, `tags`, `crates`, `crate_tracks`, `playlists`, `playlist_tracks`, `hot_cues`, `beatgrids`, `beatgrid_anchors`, `history`, `settings` ; clés étrangères activées à l'ouverture.
- Persistance hot cues par transaction (upsert de la piste, remplacement des cues) et isolement par piste, testés en mémoire et sur fichier temporaire.
- Aucun code audio/DSP touché ; SQLite n'est pas appelé depuis le callback.
- Aucune validation matérielle Phase 1/2 n'est cochée ou déclarée acquise.

## 3. Points de vigilance / limites connues (non bloquants)

- **P3-S1** : `default_database_path` duplique la logique de répertoire de configuration de `pads::default_cue_store_path` ; à factoriser lors du branchement UI/migration TSV.
- **P3-S2** : l'UI des hot cues écrit encore dans `seamless/hot_cues.tsv`, la beatgrid n'est pas persistée ; le socle SQLite n'est pas encore branché sur `src/ui/app.rs` (étape suivante de la Phase 3).
- **P3-S3** : `tests/library.rs` et le module `library` ne sont compilés que lorsque la feature `library` est active ; les jobs Miri/sanitizers sans UI ne testent donc pas le code SQLite. SQLite est une FFI C embarquée, testée par les jobs CI par défaut et la validation locale, pas sous Miri.
- **P3-S4** : le test de fichier utilise le répertoire temporaire système et nettoie son fichier ; aucun `.db` n'est commité.

## 4. Règles absolues (`docs/SPEC-V2.md` §2)

| # | Règle | État | Justification |
| --- | --- | --- | --- |
| 1 | Aucun traitement bloquant dans le thread audio | Conforme | Aucun fichier audio/DSP modifié ; `src/library` hors callback. |
| 2 | Thread audio temps réel strict, UI/DB/analyse/réseau séparés | Conforme | Le module bibliothèque n'est pas appelé par `Engine`/`Deck` ; branchement UI à venir. |
| 3 | Zéro dépassement Master, limiteur brickwall toujours actif | Conforme | Limiteur inchangé. |
| 4 | Pas de fuite mémoire, pas d'UB, sanitizers en CI | Conforme avec réserve | Code sûr, aucun `unsafe` ajouté dans le crate ; SQLite `bundled` derrière `rusqlite`. Couverture Miri/sanitizers via CI sur le périmètre sans `library` ; jobs par défaut incluent `library`. |
| 5 | Chaque fonction publique est documentée | Conforme | `#![deny(missing_docs)]` respecté, `cargo clippy -D warnings` vert. |
| 6 | Chaque module a ses tests unitaires | Conforme | 4 tests unitaires dans `src/library/mod.rs`. |
| 7 | Feature terminée = test unitaire + intégration + scénario manuel | Conforme pour l'incrément | Tests unitaires + `tests/library.rs` + scénario `MT-P3-01` dans `docs/manual-tests.md` (non exécuté matériellement, statut explicite). |
| 8 | Pas de dépendance externe sans ADR | Conforme | `docs/ADR-010-sqlite.md` (rusqlite 0.44.0 MIT, SQLite bundled domaine public). |
| 9 | Pas de chemins hardcodés | Conforme | Chemins OS (`APPDATA`, `XDG_CONFIG_HOME`, `HOME/.config`, `Library/Application Support`) et répertoire temporaire en test. |
| 10 | Formatage automatique | Conforme | `cargo fmt --all -- --check` OK. |
| 11 | Commits conventionnels | Conforme | Commit prévu `feat(library): initialiser la base SQLite versionnée`. |
| 12 | Chaque commit poussé avec CI verte | À confirmer après push | CI de base `bc6b261` verte (run `50383789009`, 8/8) ; vérifier le run du présent commit après push. |

## 5. Suivi Phase 2

La vérification Phase 2 est consignée dans `docs/phase-2-todo.md` section 4 : validations automatisées vertes sur `bc6b261` (125 tests `audio,ui`, 71 sans features, build release) et CI verte. Les points non vérifiables ici (écoute matérielle, latence réelle, xruns, 60 FPS, ASIO/JACK, corpus, redémarrages, mineurs P2-m2 à P2-m5) restent listés pour plus tard et ne sont pas cochés.
