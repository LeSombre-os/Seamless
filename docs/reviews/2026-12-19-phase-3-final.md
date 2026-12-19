# Revue — Phase 3 finale (bibliothèque, import, playlists, automix, YouTube mocké)

- **Date** : 2026-12-19
- **Phase** : Phase 3 — Bibliothèque, YouTube Music, Automix (finalisation locale)
- **Branche / base inspectée** : `V2`, changements non commités au-dessus de `638c42a`
  (`feat(library): initialiser la base SQLite versionnée`)
- **Périmètre inspecté** : `Cargo.toml`, `Cargo.lock`, `src/analysis/beatgrid.rs`,
  `src/deck/pads.rs`, `src/library/{mod,automix,http,id3,import,rules,youtube}.rs`,
  `src/ui/app.rs`, `tests/library.rs`, `docs/ADR-011` à `ADR-013`, `README.md`,
  `docs/{ARCHITECTURE,roadmap,manual-tests,phase-2-todo}.md`.
- **Spécification de référence** : `docs/SPEC-V2.md` §2 règles absolues 1 à 12
  (lignes 85–98), Phase 3 ; `AGENTS.md`.
- **Non modifié** : `main` (`341929b62850c06c00ba14b35fd810848a1fd7ec`),
  `legacy/v1.2.1/`, `docs/SPEC-V2.md`, moteur audio/DSP et callback temps réel.

## 1. Commandes exécutées et résultats

Environnement local : Windows, Rust stable, `LIBCLANG_PATH` pointant vers libclang,
feature `audio,ui` (qui active `library` via `ui`).

| Commande | Résultat |
| --- | --- |
| `cargo fmt --all -- --check` | OK |
| `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` | OK, aucun avertissement |
| `cargo test --locked --all-targets --features audio,ui` | **155 verts** : 139 lib + 9 `decode` + 1 `hot_cues` + 2 `library` + 3 `no_alloc` + 1 `smoke`, 0 échec |
| `cargo test --locked --all-targets --no-default-features` | **72 verts** : 70 lib + 1 `hot_cues` + 1 `smoke`, 0 échec ; `library` exclue comme prévu |
| `cargo build --locked --release --all-targets --features audio,ui` | OK (dépendances `library` et SQLite `bundled` compilées) |
| `git diff --check` | OK (seuls les avertissements CRLF→LF Markdown habituels) |
| `git status`, `git branch --show-current`, `git rev-parse main` | branche `V2`, `main` = `341929b6…` intact |
| CI de la base `638c42a` (run `50400615930`) | **success 8/8 jobs** (avant ce commit) |

**Non exécuté localement (aucun résultat inventé)** : CI du présent commit avant son
push ; builds Linux/macOS, Miri et sanitizers (couverts par la CI, `library` désactivée
sous `--no-default-features`) ; toute validation matérielle Phase 1/2 ; et les
validations réelles Phase 3 listées au § 5 ci-dessous.

## 2. Verdict

**CONFORME pour le périmètre local automatisé et l'UI minimale de la Phase 3, sous
réserve de la CI verte sur le commit poussé.**

- SQLite v2 versionnée (`PRAGMA user_version`), migrations v1 + v2 idempotentes,
  refus d'une version plus récente, tables `covers`, `cache_entries`, `oauth_tokens`.
- Hot cues et beatgrid branchés sur SQLite dans l'UI (`load_deck`, `SaveCues`,
  `SaveBeatgrid`, sauvegarde automatique de la beatgrid générée par l'analyse) ;
  migration unique du TSV `seamless-hot-cues-v1` via marqueur `settings`, avec
  préservation des cues déjà présents et fallback TSV si la base est indisponible.
- Import par dossier avec scan récursif, SHA-256, ID3v2.3/2.4, déduplication
  empreinte/artiste+titre et pochettes MusicBrainz/Cover Art Archive fail-safe ;
  transports et fournisseurs simulés dans les tests.
- Crates, playlists manuelles/smart (parseur de règles DNF), recherche floue et tri
  multi-colonnes, historique, pochettes ; aide à la sélection BPM ±3 %/Camelot et plan
  automix fade/cut/tempo match.
- YouTube Music : OAuth PKCE mocké, jetons XSalsa20Poly1305, cache AES-256-GCM,
  recherche/playlists et `yt-dlp` derrière transports/runner mockés ; avertissement CGU
  affiché dans l'UI.
- Aucun appel SQLite, import, réseau ou `yt-dlp` dans le callback audio ; aucun code
  du moteur audio ou du limiteur modifié.
- Les validations réelles impossibles ici restent explicitement non cochées dans
  `docs/phase-2-todo.md` et `docs/manual-tests.md`.

## 3. Points de vigilance / limites connues (non bloquants)

- **P3-F1** : l'UI Bibliothèque est minimale (import par dossier, recherche/tri,
  chargement A/B, création crate/smart, boutons Suggérer/Automix). Le glisser-déposer
  vers la bibliothèque, l'édition complète des crates/playlists et l'enchaînement
  automix réel dans le moteur audio ne sont pas branchés ; seul le plan est calculé.
- **P3-F2** : l'import de dossier depuis l'UI est synchrone et peut bloquer le thread UI
  sur un gros corpus ; le scan interne est parallèle mais l'écriture SQLite reste dans
  la transaction d'import. Un import réel 10k (< 2 min, DB < 500 Mo) reste à mesurer.
- **P3-F3** : les clés de chiffrement 32 octets sont fournies par l'appelant et ne sont
  pas encore protégées par un trousseau OS ; aucun échange OAuth/API/yt-dlp réel n'est
  validé.
- **P3-F4** : la migration TSV est volontairement unique (marqueur `settings`) et
  n'écrase pas les cues déjà en base ; un TSV modifié après migration n'est pas
  réimporté. Le chargement TSV illisible reste silencieux (comportement Phase 2).
- **P3-F5** : `tests/library.rs` et le module `library` sont compilés uniquement avec
  la feature `library` ; Miri/sanitizers sans features ne couvrent pas SQLite.
- **P3-F6** : la beatgrid générée par l'analyse est désormais persistée
  automatiquement si aucune beatgrid n'existe ; une beatgrid chargée depuis SQLite
  n'est pas écrasée par une nouvelle analyse. Les modifications manuelles déclenchent
  `SaveBeatgrid`.

## 4. Règles absolues (`docs/SPEC-V2.md` §2)

| # | Règle | État | Justification |
| --- | --- | --- | --- |
| 1 | Aucun traitement bloquant dans le thread audio | Conforme | Aucun code audio/DSP modifié ; SQLite, import, HTTP et `yt-dlp` restent hors callback. |
| 2 | Thread audio temps réel strict, UI/DB/analyse/réseau séparés | Conforme | Appels bibliothèque/réseau dans l'UI ou des threads dédiés ; aucun appel dans `Engine`/`Deck`. |
| 3 | Zéro dépassement Master, limiteur brickwall toujours actif | Conforme | Limiteur et moteur inchangés. |
| 4 | Pas de fuite mémoire, pas d'UB, sanitizers en CI | Conforme avec réserve | Code sûr, aucun `unsafe` ajouté ; SQLite `bundled` et crates RustCrypto testés par les jobs par défaut ; Miri/sanitizers restent sur le périmètre sans `library`. |
| 5 | Chaque fonction publique est documentée | Conforme | `#![deny(missing_docs)]` respecté, `cargo clippy -D warnings` vert. |
| 6 | Chaque module a ses tests unitaires | Conforme | Tests dans `mod.rs`, `import.rs`, `id3.rs`, `rules.rs`, `automix.rs`, `youtube.rs` (27 tests `library::` + intégration). |
| 7 | Feature terminée = test unitaire + intégration + scénario manuel | Conforme pour le périmètre local | Tests unitaires, 2 tests d'intégration `tests/library.rs`, scénarios `MT-P3-01` à `MT-P3-05` dans `docs/manual-tests.md` (statut non exécuté explicite). |
| 8 | Pas de dépendance externe sans ADR | Conforme | `ADR-010` (rusqlite), `ADR-011` (ureq/serde_json), `ADR-012` (sha2/base64/rand), `ADR-013` (aes-gcm/crypto_secretbox) ; licences MIT/Apache-2.0, aucune GPL. |
| 9 | Pas de chemins hardcodés | Conforme | Répertoires de configuration OS (`default_database_path`, `default_cue_store_path`), répertoire temporaire système dans les tests ; aucun chemin absolu ajouté. |
| 10 | Formatage automatique | Conforme | `cargo fmt --all -- --check` OK. |
| 11 | Commits conventionnels | Conforme | Commit prévu : `feat(library): finaliser la phase 3 locale` sur `V2`. |
| 12 | Chaque commit poussé avec CI verte | À confirmer après push | Base `638c42a` : run `50400615930` 8/8 vert ; vérifier le run du présent commit après push. |

## 5. Validations réelles restant à faire (non cochées)

- Import réel d'un corpus d'environ 10 000 fichiers audio : durée < 2 min, DB < 500 Mo,
  qualité des tags ID3 et des pochettes réelles.
- Écoute d'un automix de 5 morceaux sans silence ni clic (le plan et les transitions
  sont testés, pas la lecture audio enchaînée).
- OAuth Google/YouTube Music réel, consentement utilisateur, API de recherche/playlists
  et résolution `yt-dlp` réelle.
- Protection de la clé maîtresse (trousseau OS) et chiffrement de secrets réels.
- UI : 60 FPS avec bibliothèque, glisser-déposer bibliothèque, gestion complète
  crates/playlists, redémarrages multi-sessions SQLite/TSV.
- Toutes les validations matérielles Phase 1/2 déjà consignées dans
  `docs/phase-2-todo.md` et `docs/manual-tests.md`.

## 6. Correctifs Phase 2 inclus

- **P2-m5** : `BeatGrid::set_first_beat` refuse un premier temps situé au-delà de la
  deuxième ancre ; test `first_beat_cannot_cross_next_anchor` (5 tests beatgrid verts).
- **P2-m4** : le fichier temporaire TSV est unique par compteur atomique
  (`TEMP_COUNTER`) en plus du PID ; la collision de deux sauvegardes concurrentes est
  évitée. Le chargement d'un TSV illisible reste silencieux et documenté.
- La migration SQLite des hot cues et de la beatgrid est désormais branchée dans l'UI.
