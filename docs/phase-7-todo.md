# Todo Phase 7 — Bêta club : packaging/signature multi-OS, checklist matérielle guidée, télémétrie locale

- **Date** : 2026-12-22
- **Branche** : `V2`
- **Référence** : proposition Phase 7, `docs/SPEC-V2.md` (critères club :
  latence < 10 ms, zéro drop audio, UI ≥ 60 FPS).
- **Règle** : ne jamais cocher une validation non mesurée. Les tests
  automatisés sont distingués des validations matérielles/OS/signature, qui
  restent `[ ]`.

## 1. 7.1 Télémétrie locale des xruns/latences — fait localement (automatisé)

- [x] `src/diagnostics.rs` : `AudioSnapshot::capture(&EngineHandle)` lit les
  atomics du moteur hors callback (aucun lock, aucune allocation, aucune I/O).
- [x] Champs collectés : `xruns`, `deck_underruns[4]`, `deck_playing[4]`,
  `cue_overflows`, `cue_underruns`, `device_errors`,
  `master_tap_overflows[2]`, `master_tap_attached`, `master_tap_active`,
  `deck_effect_slots_active`, `master_effect_slots_active`,
  `sampler_active_pads`, `sampler_recording`, `sample_rate`, `buffer_frames`,
  `limiter_latency_frames`.
- [x] Latences connues : `buffer_latency_ms()` (dernier bloc rendu / taux),
  `limiter_latency_ms()` (look-ahead limiteur master), `known_latency_ms()`
  (somme des deux). La latence du pilote et du périphérique n'est pas exposée
  par le moteur et n'est donc pas comptée.
- [x] `error_total()` et `playing_decks()` pour un indicateur de santé et
  l'occupation des emplacements.
- [x] Moteur (`src/audio/engine.rs`) : deux atomics supplémentaires seulement,
  `buffer_frames` (écrit à chaque `render`) et `sampler_active_pads` (écrit en
  fin de `render`), plus `EngineHandle::sample_rate()` et
  `EngineHandle::limiter_latency_frames()` (métadonnées immuables calculées à
  la construction). Aucune allocation, aucun lock, aucun log dans le callback.
- [x] `DiagnosticsMonitor` : journal circulaire préalloué de
  `JOURNAL_CAPACITY = 64` `DiagnosticsEvent` ; le premier `observe` sert de
  référence, les suivants enregistrent les deltas positifs par compteur
  (`CounterKind::{Xrun, DeckUnderrun, CueOverflow, CueUnderrun, DeviceError,
  MasterTapOverflow}`). Aucun horodatage interne : l'horloge UI reste à
  l'appelant.
- [x] Tests unitaires `src/diagnostics.rs` (4) : capture vide et latence
  limiteur, underrun + taille de bloc, premier instantané ignoré puis deltas,
  saturation du journal circulaire et `clear`.
- [x] Tests d'intégration `tests/diagnostics.rs` (3) : compteurs réels du
  moteur (underrun platine, overflow prise master, slots occupés, latences),
  deltas xrun/cue/device via `EngineShared`, absence d'allocation de
  `AudioSnapshot::capture` et `DiagnosticsMonitor::observe` (allocateur
  compteur local au fichier, `tests/no_alloc.rs` non modifié).
- [ ] Validation réelle : zéro xrun et zéro underrun sur 10 minutes de lecture
  club avec le backend et le matériel cibles (scénario à reporter dans
  `docs/manual-tests.md`, non modifié dans ce lot).
- [ ] Validation réelle : latence totale mesurée (boucle physique ou horloge
  audio) < 10 ms ; `known_latency_ms()` ne mesure que l'interne.
- [ ] Validation réelle : 4 platines + sampler + effets + 2 prises master
  pendant 30 min sans xrun ni erreur device.
- [ ] Persistance du journal de télémétrie sur disque/UI : non implémentée
  (hors périmètre, `src/ui/*` non modifié).

## 2. 7.2 Checklist matérielle guidée — procédure écrite, exécution réelle `[ ]`

La checklist s'appuie uniquement sur `AudioSnapshot` et `DiagnosticsMonitor`
pour rester reproductible sans instrumentation externe.

- [x] Checklist rédigée ci-dessous et adossée aux champs publics de
  `AudioSnapshot`.
- [ ] Exécution sur machine club Windows (WASAPI, puis ASIO si SDK Steinberg
  disponible).
- [ ] Exécution sur machine club macOS (CoreAudio).
- [ ] Exécution sur machine club Linux (ALSA, puis JACK si disponible).
- [ ] Tableau de mesures rempli et joint à la revue de bêta.
- [ ] Écran/panneau UI dédié à la télémétrie (non fait, `src/ui/*` hors
  périmètre).

### Procédure de préflight

1. **Backend et sortie** : démarrer avec le backend cible et la sortie master
   (et cue si utilisée) ; noter `sample_rate`, `buffer_frames` et le nom du
   périphérique.
2. **Latence interne** : relever `buffer_latency_ms()` (doit refléter la
   taille de bloc réellement demandée), `limiter_latency_ms()` (≥ 1,5 ms) et
   `known_latency_ms()`. Si `known_latency_ms()` approche 10 ms, réduire le
   buffer avant tout autre réglage ; la marge restante couvre le pilote et le
   périphérique.
3. **Occupation** : vérifier `playing_decks()`, `deck_effect_slots_active`,
   `master_effect_slots_active`, `master_tap_attached`/`master_tap_active`,
   `sampler_active_pads` et `sampler_recording` correspondent à l'état voulu.
4. **Session de 10 minutes** : créer `DiagnosticsMonitor::new()`, appeler
   `observe(AudioSnapshot::capture(&handle))` à chaque rafraîchissement UI
   (le premier appel est la référence). En fin de session, le journal doit
   être vide (`len() == 0`) et `error_total() == 0`.
5. **En cas d'incident** : chaque `DiagnosticsEvent` donne `kind`, `delta`,
   `total`, `buffer_frames` et `sample_rate` au moment du saut. Un underrun de
   platine isolé oriente vers le décodeur/ring ; un xrun ou une erreur device
   oriente vers le backend, la taille de bloc ou le pilote ; un
   `CueOverflow`/`CueUnderrun` oriente vers la sortie cue.

### Tableau de mesures (à remplir lors de la validation réelle)

| Date | OS | Backend | Buffer (trames) | Buffer (ms) | Limiteur (ms) | Xruns | Underruns decks | Cue over/under | Erreurs device | Verdict |
|------|----|---------|-----------------|-------------|---------------|-------|-----------------|----------------|----------------|---------|
| `[ ]` | | | | | | | | | | |

## 3. 7.3 Packaging et signature multi-OS — scripts/docs locaux faits, réel `[ ]`

- [x] `docs/packaging.md` : prérequis par OS, commandes de vérification, usage
  des scripts, variables d'environnement, où signer (Authenticode, `codesign`
  + `notarytool` + `stapler`, SHA-256/GPG Linux), notes de distribution,
  checklist release.
- [x] `scripts/build-release.ps1` : refuse un working tree sale
  (`-AllowDirty` pour dérogation), lance fmt/clippy/tests sauf `-SkipTests`,
  `cargo build --locked --release`, crée
  `target/dist/seamless-<version>-windows-<arch>.zip` (binaire + `README.md` +
  `LICENSE`) et affiche le SHA-256. Aucune signature réelle.
- [x] `scripts/build-release.sh` : équivalent Linux/macOS/Git Bash avec
  options `--allow-dirty`, `--skip-tests`, `--output`, archive
  `target/dist/seamless-<version>-<os>-<arch>.tar.gz` et SHA-256.
- [x] Syntaxe des scripts vérifiée localement (parse PowerShell, `bash -n`) ;
  aucun chemin absolu, aucun secret.
- [ ] Exécution réelle `scripts/build-release.ps1` sur Windows puis lancement
  de l'archive extraite sur machine vierge (sans Rust).
- [ ] Exécution réelle `scripts/build-release.sh` sur macOS Intel et Apple
  Silicon, puis lancement sur machine vierge.
- [ ] Build universel macOS (`lipo`) et éventuel bundle `.app` : non
  automatisé.
- [ ] Exécution réelle sur Linux x86_64 puis lancement sur machine vierge.
- [ ] Signature Windows Authenticode : certificat et horodatage non
  disponibles, commandes non exécutées.
- [ ] Notarisation macOS : compte Apple Developer, certificat et profil
  `notarytool` non disponibles, commandes non exécutées.
- [ ] Paquets Linux (`.deb`, AppImage, Flatpak) et signature GPG : non
  produits.
- [ ] Workflow CI de release et publication d'artefacts : `.github/workflows/*`
  non modifié dans ce lot.
- [ ] ASIO et JACK compilés/validés dans une archive de release (hors build
  par défaut).

## 4. 7.4 Thème clair, préférences persistantes et sauvegarde portable — fait localement (automatisé)

- [x] `src/config.rs` : chemins de configuration OS (`config_dir`) et écriture atomique
  partagée (`write_atomic`, fichier temporaire voisin puis renommage). La base
  SQLite, les hot cues et le mapping utilisent ce répertoire standard.
- [x] `src/controller/mapping.rs` : `default_mapping_path()` pointe sur
  `<config>/seamless/mapping.json` (plus de fichier temporaire lié au PID) ;
  sauvegarde atomique et test de chemin.
- [x] `src/ui/theme.rs` : thème clair (`LIGHT_*`, `ThemeMode`) en plus du thème
  sombre, `apply_theme(ctx, mode)` bascule les deux styles egui, helpers
  adaptés au thème (`color_for`, `deck_color_for`, `xrun_color_for`,
  `fps_color_for`) et contrastes WCAG clairs/sombres testés.
- [x] `src/ui/preferences.rs` : préférences UI (thème, vue, sampler, stems) en
  JSON versionné `preferences.json`, sauvegarde atomique et repli sur les
  défauts si fichier absent/corrompu/version inconnue ; tests unitaires dédiés.
- [x] `src/library/backup.rs` : export/import transactionnel des crates,
  playlists et membres ordonnés par chemin de piste (règles seules pour les
  playlists intelligentes), validation des noms/doublons/bornes/règles, rejet
  des sauvegardes invalides ; tests unitaires et test d'intégration disque.
- [x] `src/ui/backup.rs` : sauvegarde portable `seamless-backup` version 1
  (préférences, mapping, collections), lecture/écriture atomique, validation
  complète, tests fichier temporaire/fichier invalide/version/absence de secrets.
- [x] `src/ui/app.rs` : chargement/sauvegarde automatique des préférences,
  bascule de thème immédiate, panneau `Préférences / Sauvegarde` dans Racks
  (chemin, boutons Sauvegarder/Restaurer, confirmation de remplacement,
  statut/erreurs lisibles).
- [ ] Validation visuelle réelle du thème clair (écrans/matériel, WCAG
  perceptuel) et scénario manuel MT-P7-04 exécuté.
- [ ] Restauration réelle testée sur une machine vierge/autre OS avec une
  bibliothèque existante et un mapping matériel.

## 5. Mode Auto-DJ — fait localement (automatisé)

- [x] `src/library/auto_dj.rs` : machine à états (`Idle`, `Preparing`, `Playing`,
  `Syncing`, `Crossfading`, `LoadingNext`, `Paused`, `Takeover`, `Error`),
  sélection `Sequential`/`Smart` avec repli progressif, anti-répétition,
  planification des transitions (`Fade`, `Cut`, `TempoMatch`), points
  d'entrée/sortie sur beatgrid/hot cues, rampes de tempo/phase, échange de
  basses limité aux transitions longues avec analyse entrante réelle, reprise
  manuelle, pause, fondu d'urgence et gestion des échecs de chargement.
- [x] `src/ui/auto_dj.rs` : exécuteur `AutoDjRuntime` et trait hôte
  `AutoDjHost`, boucle d'événements bornée, traduction des sélections et
  chargements en commandes moteur ; 4 tests à hôte factice.
- [x] `src/ui/app.rs` : panneau Auto-DJ (sources Bibliothèque/Crate/Playlist/
  Historique, mode de sélection, politique de transition, durée de fondu,
  boucle, quantification, contrôles Démarrer/Pause/Reprendre/Prendre la
  main/Fondu d'urgence/Réessayer/Arrêter, état, file, erreurs, statistiques et
  notices), persistance de la configuration et de la file dans SQLite,
  historique des lectures enregistré via `Library::record_history`.
- [x] `src/library/mod.rs` : accès générique `Library::get_setting` /
  `set_setting` (upsert de la table `settings`).
- [x] Tests automatisés : 35 tests unitaires du cœur, 4 tests de l'exécuteur,
  3 tests d'intégration SQLite (`tests/auto_dj.rs`) verts ; scénarios manuels
  `MT-AUTODJ-01` à `MT-AUTODJ-10` ajoutés dans `docs/manual-tests.md`.
- [ ] Validation réelle : session club de 30 minutes avec enchaînements
  automatiques sans drop audio, mesure de latence < 10 ms et écoute des
  transitions (MT-AUTODJ-01 à MT-AUTODJ-10) — non exécutée, reste `[ ]`.

## 6. Critères d'acceptation Phase 7

- [x] Télémétrie locale des xruns/underruns/overflows/erreurs device exposée
  par `AudioSnapshot::capture` sans allocation côté callback.
- [x] Taille de bloc, look-ahead limiteur et latences internes connues
  calculées à partir du moteur (`buffer_latency_ms`, `limiter_latency_ms`,
  `known_latency_ms`).
- [x] Slots occupés exposés (platines en lecture, effets actifs, prises master,
  pads sampler, Loop Recorder).
- [x] Journal circulaire préalloué de deltas (`DiagnosticsMonitor`,
  64 événements) avec tests unitaires et d'intégration.
- [x] Absence d'allocation vérifiée pour `AudioSnapshot::capture` et
  `DiagnosticsMonitor::observe` (test d'intégration dédié).
- [x] Checklist matérielle guidée rédigée avec seuils et tableau de mesures.
- [x] Scripts et documentation de packaging multi-OS fournis sans signature
  réelle ni chemins absolus.
- [x] Thème clair/sombre, préférences UI et mapping persistants dans la
  configuration OS avec écriture atomique.
- [x] Sauvegarde/restauration portable JSON versionnée (préférences, mapping,
  crates/playlists/membres) sans secrets, avec confirmation de remplacement.
- [x] Mode Auto-DJ : machine à états, sélection séquentielle/Smart, transitions
  planifiées, exécuteur UI, persistance SQLite et tests unitaires/intégration
  verts (35 + 4 + 3).
- [ ] Zéro xrun/underrun mesuré sur 10 min en conditions club réelles.
- [ ] Latence réelle < 10 ms mesurée sur matériel.
- [ ] Session 4 platines + sampler + prises master 30 min sans incident.
- [ ] Archives release réellement construites, signées/notarisées et testées
  sur machines vierges des trois OS.

## 7. Validations restantes `[ ]` (récapitulatif)

- [ ] Télémétrie : mesure réelle 10 min / 30 min sur matériel club (Windows,
      macOS, Linux).
- [ ] Thème clair : validation visuelle réelle et scénario MT-P7-04 exécuté.
- [ ] Sauvegarde/restauration : essai réel sur machine vierge/autre OS.
- [ ] Télémétrie : latence réelle mesurée < 10 ms ; latence pilote non
      observable par le snapshot actuel.
- [ ] Checklist matérielle : exécutée et tableau rempli sur au moins une
      machine club par OS cible.
- [ ] Packaging : exécution des scripts sur chaque OS et test des archives sur
      machine vierge.
- [ ] Signature Windows Authenticode.
- [ ] Signature + notarisation macOS.
- [ ] Distribution Linux (paquets, SHA-256/GPG).
- [ ] CI de release (workflow, publication) — hors périmètre de ce lot.
- [ ] Scénarios manuels MT-P7-01 à MT-P7-04 définis dans `docs/manual-tests.md` ;
      exécution réelle restant à faire.
- [ ] Scénarios Auto-DJ MT-AUTODJ-01 à MT-AUTODJ-10 : exécution réelle,
      écoute des transitions et session club de 30 min restant à faire.
