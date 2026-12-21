# Revue avant push — dettes locales Phases 2 à 6

- **Date** : 2026-12-22
- **Branche** : `V2`
- **Base** : `145bf21` (Phase 6 finale)

## Changements relus

- **Phase 6 — enregistrement** (`src/audio/record.rs`, `src/audio/engine.rs`,
  `tests/phase6.rs`) :
  - `Sink` créé synchroniquement dans `RecordingSession::start` : un chemin
    invalide échoue immédiatement (`recording_start_fails_immediately_on_invalid_path`).
  - FLAC encodé par blocs de 4 096 trames via `flacenc` (`FlacWriter`), en-tête
    `STREAMINFO` réécrit à l'arrêt, mémoire bornée ; test de décodage exact
    WAV/FLAC sur 4 101 trames (bloc complet + queue courte).
  - `Drop` désactive la prise master (`dropping_unfinished_sessions_disables_master_taps`) ;
    `EngineShared::set_master_tap_active` exposé au handle et au `Drop`.
- **Phase 6 — diffusion** (`src/broadcast.rs`, `tests/phase6.rs`) :
  - connexion TCP, en-têtes HTTP et initialisation de l'encodeur MP3 réalisés
    dans `BroadcastSession::start` avant le thread ; test d'hôte injoignable
    (`broadcast_start_fails_immediately_when_server_is_unreachable`) et `Drop`
    qui coupe la prise.
- **Phase 2 — sync simulée** (`tests/sync_latency.rs`) : 2 tests rejouant la
  boucle PI de l'UI sur 60 s avec deux beatgrids et des latences
  stretch/ring distinctes ; écart audible compensé < 1 ms, contre-épreuve non
  compensée > 20 ms.
- **Phases 2/3 — persistance** (`tests/hot_cues.rs`, `tests/library.rs`) :
  3 cycles sauvegarde/relecture TSV avec renommage/déplacement/effacement,
  import TSV unique persistant après réouverture SQLite, persistance des
  membres de crates/playlists, smart playlists et historique.
- **Phase 3 — bibliothèque/UI** (`src/library/mod.rs`, `src/ui/app.rs`,
  `tests/library.rs`) : `rename_crate`, `rename_playlist`,
  `update_playlist_rules` (validation du DSL), panneau Bibliothèque complet
  (listes, création, renommage, suppression, membres, règles smart) et
  glisser-déposer de fichiers/dossiers importés dans la bibliothèque sans
  casser le chargement deck des fichiers.
- **Docs** : `docs/licences.md` (audit manuel via `cargo metadata`, décision
  MIT, choix `r-efi` MIT/Apache-2.0 et `self_cell` Apache-2.0, MPL-2.0
  `symphonia`, notices OFL, hygiène secrets/chemins), note MPL dans ADR-004,
  cases cochées dans `phase-2-todo.md`, `phase-4-todo.md`, `phase-6-todo.md`.
  Toutes les validations matérielles/réseau/GPU/écoute/60 FPS restent `[ ]`.

## Vérifications exécutées

- `cargo fmt --all -- --check` : OK.
- `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` : OK.
- `cargo test --locked --all-targets` : OK — 196 lib, 0 main, 4
  controller_phase5, 9 decode, 2 hot_cues, 4 library, 7 no_alloc, 10 phase6,
  1 smoke, 2 sync_latency = **235 tests, 0 échec**.
- `cargo test --locked --no-default-features` : OK — 73 lib + 2
  sync_latency, 0 échec.
- `cargo test --locked --doc` : OK.
- `cargo build --locked --release` : OK (1 min 24 s).
- Vérification de démarrage : `target/release/seamless.exe` reste vivant
  pendant 6 s (processus arrêté ensuite proprement), aucune sortie d'erreur.
  Interaction visuelle/clavier/souris non testée.
- `git diff --check` : aucune erreur.

## Règles absolues SPEC §2

1. Branche `V2` uniquement, `main` intacte : respecté.
2. Aucun secret, chemin absolu codé en dur ni binaire lourd : audit dans
   `docs/licences.md`.
3. Callback audio sans allocation/lock/log/I/O : inchangé ; tests `no_alloc`
   verts (7).
4. Limiteur brickwall toujours dernier : inchangé.
5. Dépendances MIT / ADR : aucune nouvelle dépendance ; audit et ADR mis à jour.
6. Documentation publique (`#![deny(missing_docs)]`) : OK.
7. Tests unitaires + intégration + scénarios manuels : ajoutés ; scénarios
   réels restent `[ ]`.
8. UI hors callback, pas de réseau au démarrage : inchangé.
9. SQLite/import hors callback : inchangé.
10. Aucune GPL imposée : vérifié dans `docs/licences.md`.
11. `legacy/v1.2.1/` intact : inchangé.
12. CI verte avant push effectif : à vérifier après push (run local vert).

## Limites et validations réelles restant `[ ]`

- Validations matérielles/audio/GPU/réseau Phase 1 à 6 inchangées : écoute,
  CPU/SNR, stabilité, DDJ-400/DVS, Icecast/OBS, décodage vidéo/GPU, sync
  visible ±1 frame, karaoké réel, `.cue` tiers, 60 FPS.
- FLAC : un enregistrement total inférieur à 16 trames produit un
  `STREAMINFO` invalide pour Symphonia (cas dégénéré < 0,4 ms) ; `Drop`
  laisse le producteur inactif attaché jusqu'au prochain `attach`/render.
- UI Bibliothèque : import par glisser-déposer synchrone sur le thread UI
  (comme l'import existant) ; aucune validation visuelle automatisée.
- Audit licences fondé sur les champs `license` de `cargo metadata`
  (`cargo-deny`/`cargo-about` non installés).

## Conclusion

Dettes locales traitables sans matériel exécutées et couvertes par tests ;
l'application compile, passe tous les tests et démarre en release. Toutes les
validations impossibles ici restent explicitement `[ ]`. Prêt pour commit,
push et vérification CI.
