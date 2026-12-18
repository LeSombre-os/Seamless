# ADR-010 — SQLite embarqué via rusqlite pour la bibliothèque

- **Statut** : accepté
- **Date** : 2026-12-18
- **Décideurs** : utilisateur, agent de développement

## Contexte

La Phase 3 exige une bibliothèque locale-first avec un schéma versionné, des
migrations, des transactions et les tables `tracks`, `tags`, `crates`,
`crate_tracks`, `playlists`, `playlist_tracks`, `hot_cues`, `beatgrids`,
`history` et `settings`. Le projet reste sous licence MIT et doit fonctionner
sur Windows, macOS et Linux sans imposer l'installation d'une bibliothèque
SQLite système. La base ne doit jamais être utilisée depuis le callback audio.

## Décision

Utiliser **rusqlite 0.44.0** (`rusqlite`), sous licence **MIT**, avec la feature
`bundled` (SQLite, domaine public) pour embarquer le moteur SQLite dans le
binaire.

- La dépendance est optionnelle via la feature Cargo `library` ; les features
  `ui` puis `app` l'activent, tandis que `--no-default-features` et les jobs
  Miri/sanitizers sans UI ne la compilent pas.
- Le module `src/library/mod.rs` expose `Library::open`, `open_in_memory`,
  `migrate`, `schema_version`, `save_hot_cues` et `load_hot_cues`.
- Le schéma est versionné par `PRAGMA user_version` ; chaque migration est
  appliquée dans une transaction et une base plus récente que
  `SCHEMA_VERSION` est refusée (`LibraryError::SchemaTooRecent`).
- Les clés étrangères sont activées à l'ouverture ; les chemins sont dérivés des
  répertoires standard de l'OS (`seamless/seamless.db`).
- Toute écriture SQLite se fera dans les threads UI/bibliothèque, jamais dans
  le callback audio.

## Conséquences

- La compilation embarque SQLite (build C) : temps de build et taille du binaire
  légèrement supérieurs, aucune dépendance système à installer.
- Les tests utilisent une base en mémoire (`open_in_memory`) et un fichier
  temporaire pour vérifier la persistance entre deux connexions.
- Les hot cues restent dans le fichier TSV `seamless/hot_cues.tsv` jusqu'à leur
  migration vers la table `hot_cues` ; le socle SQLite est prêt pour cette
  étape et pour l'import de la bibliothèque.
- Un changement de crate SQLite nécessitera un nouvel ADR.
