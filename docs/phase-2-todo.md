# Phase 2 — points à vérifier et choses à modifier

> État au 2026-12-18, après les commits `9767ecf` à `bc6b261` et la revue
> `docs/reviews/2026-12-18-phase-2.md` (plage `a519e92..eedee2e`).
> Ce fichier recense ce qui **ne peut pas être validé ici** (matériel, écoute, corpus)
> et les **limites/améliorations connues** du code Phase 2. Aucun de ces points ne doit
> être coché sans preuve. Tous les points non vérifiables ici sont conservés ci-dessous
> pour les phases suivantes.

## 1. Validations impossibles sans matériel ou corpus

- [ ] **Écoute réelle du Key Lock / pitch** à ±20 % : le test FFT synthétique à 440 Hz
  passe, mais la qualité subjective (voix, transitoires, basses) n'est pas vérifiée.
- [ ] **Écoute réelle du brake/start** : rampe linéaire testée unitairement, mais fluidité et absence de clic sur musique réelle non vérifiées.
- [ ] **Dérive de sync audible < 1 ms sur 60 s** sur deux decks réels et deux cartes/backend.
- [ ] **Latence réelle** du worker Signalsmith et latence totale de sortie : l'UI affiche
  désormais les latences internes `input_latency`/`output_latency` du `Stretch`
  (via `PlaybackControl::stretch_latency`), mais la latence du périphérique/backend et
  la latence totale restent à mesurer.
- [ ] **Zéro xrun sur 10 min** avec le time-stretch actif (Phase 1 + Phase 2).
- [ ] **60 FPS** de l'UI avec le time-stretch et le sync actifs.
- [ ] **ASIO/JACK** avec workers de stretch (non compilés par la CI).
- [ ] **Corpus réel de 10 morceaux** pour le BPM/tonalité (Phase 1) et pour vérifier le
  beatgrid sur des morceaux réels.
- [ ] **Scratch matériel** (geste utilisateur, analyse spectrale des clics sur signal réel).
- [ ] **Loop Roll, Slip et Slicer matériels** : continuité aux raccords, précision de la position virtuelle Slip/au relâchement du Loop Roll et restauration de boucle au relâchement du Slicer.
- [ ] **Persistance réelle des hot cues** sur plusieurs redémarrages (le fichier TSV et son écriture atomique sont couverts par tests unitaires/intégration, mais la validation multi-session matérielle reste à faire ; migration SQLite en Phase 3).
- [ ] **Scratch/Cue/Seek** sur tous les formats et périphériques.

## 2. Limites/améliorations techniques connues

- [x] **Ring de sortie du stretch** : réduit de 32 768 à 8 192 échantillons (≈85 ms à 48 kHz) ; la marge anti-underrun réelle reste à mesurer (voir validations matérielles).
- [x] **Sync phase** : le worker publie désormais `audible_position_frames` en déduisant
  la latence du ring de sortie (8 192 échantillons) et les latences `input_latency` /
  `output_latency` de Signalsmith ; l'UI utilise cette position pour la phase et
  n'intègre le correcteur PI que lorsque les deux platines jouent réellement
  (`EngineHandle::deck_playing`). Validé par tests unitaires (compensation, worker,
  contrôle, moteur) ; la latence réelle du périphérique n'est pas mesurée et la
  dérive audible < 1 ms/60 s reste à vérifier matériellement (MT-P2-03).
- [x] **Master deck côté UI** : sélecteur « Master auto / Master A / Master B » dans la barre de mixage (`sync_deck_pair`) ; le follower reste choisi uniquement si sa case sync est active. Validé par tests unitaires, à vérifier matériellement (MT-P2-03).
- [x] **Brake/Start configurable** : rampe de vitesse dans le worker (`RateRamp`), sliders UI 50–2 000 ms, bouton Stop avec freinage et retrait du consumer après freinage ; validé par tests unitaires, à écouter sur matériel réel (MT-P2-04).
- [ ] **Scratch** : historique arrière seulement (offset positif saturé) ; UI limitée à un offset signé -3..+3 s et une case Scratch (pas de geste continu). Le test synthétique de continuité et d'analyse spectrale (ratio HF < 0,01) est vert, mais l'analyse sur signal matériel reste à faire. La reprise passe par un seek fiabilisé (ring source vidé, pré-roll Signalsmith 0,15 s pour éviter le silence après reset), mais le ring de sortie du worker peut encore contenir jusqu'à ~85 ms d'anciens échantillons. Le temps virtuel Slip est approximé par horloge UI (`dt × current_rate`) plutôt que par les trames réellement rendues par le worker.
- [x] **Seek décodeur** : handshake générationnel entre `PlaybackControl`, décodeur et
  worker (ack du décodeur, vidage du ring source, ack de drain, remise à zéro du stretch
  et de l'historique) plus pré-roll STFT Signalsmith de 0,15 s en amont de la cible pour
  éviter le silence après reset ; clic waveform et tête de lecture suivant la position.
  Validé par tests unitaires et tests d'intégration WAV 440/880 (seek handshaké, wrap,
  Loop Roll, Slip), à vérifier matériellement (MT-P2-02).
- [x] **Analyse / beatgrid** : premier temps automatique (`first_beat_seconds`), `BeatGrid` éditable (décalage, BPM, ancres multiples, suppression) et tap tempo (`bpm_from_taps`) ; phase de sync UI calculée via `BeatGrid::phase_at`. Validé par tests unitaires, alignement sur corpus réel non vérifié.
- [x] **Hot cues et Beat Jump** : `HotCueBank` (8 pads colorés par deck, nommables, effaçables) et `beat_jump_target` (±1/2/4/8/16 temps, borné à la durée) ; UI pads par deck, seek via `PlaybackControl`. Hot cues persistés par piste dans `seamless/hot_cues.tsv` (clé chemin canonique, échappement des champs, écriture atomique, préservation des autres pistes) via `load_hot_cues`/`save_hot_cues` ; validé par tests unitaires et test d'intégration, redémarrage réel à vérifier (MT-P2-06) ; migration SQLite en Phase 3.
- [x] **Loops manuel et longueur** : `PlaybackControl` porte une plage `[start, end[` (`set_loop`, `clear_loop`, `loop_range`) ; UI boutons « In », « Out », « Auto » (longueur 1/32 à 32 temps selon BPM) et « Loop off » ; le worker déclenche un seek au début de boucle quand la position dépasse la fin. Validé par tests unitaires et test d'intégration WAV 440/880, non validé matériellement (MT-P2-07) ; le wrap réinitialise le stretch et peut produire un léger raccord.
- [x] **Loop Roll, Slip et Slicer** : `LoopRoll` et `slice_range` dans `src/deck/pads.rs`, `SlipClock` pour la position virtuelle, atomiques `slip`/`slip_target` dans `PlaybackControl`, sortie scratch vers la cible Slip ; UI Loop Roll (1/8→2 temps), case Slip (Flux) et 8 boutons Slicer momentanés restaurant la boucle précédente. Validé par tests unitaires et tests d'intégration WAV 440/880, non validé matériellement (MT-P2-08) ; le wrap/seek réinitialise le stretch et peut produire un léger raccord.
- [x] **`EngineCommand::SetTrackInfo/SetSync` et master côté moteur** :
  `EngineCommand::SetTrackInfo { deck, bpm }` et `SetSync { sync, master }` alimentent
  les atomiques `EngineShared::{track_bpm, sync_enabled, sync_master}` dans le callback
  (sans allocation) ; `EngineHandle::{set_track_info, track_bpm, set_sync, sync_pair}`
  exposent l'état, et l'UI pousse les infos d'analyse, les cases Sync et le choix
  Auto/A/B puis lit `sync_pair()` pour le couple maître/suiveur. Validé par test unitaire
  moteur (`sync_and_track_info_are_managed_by_engine`). Limite : la boucle tempo/phase
  (pitch follower, PI) reste calculée côté UI à partir de la beatgrid éditable ; aucune
  phase n'est calculée dans le callback audio.
- [x] **Allocation dans le callback** : test `no_alloc` étendu au chemin avec un deck
  stretché branché (`engine_render_with_stretch_worker_does_not_allocate`, source sin 440 Hz,
  worker Signalsmith actif, 100 rendus sous compteur d'allocation, worker hors mesure) ;
  validé localement (allocations/désallocations nulles dans le callback).
- [x] **Revue `code-reviewer`** effectuée : `docs/reviews/2026-12-18-phase-2.md`
  (verdict : conformité partielle, aucun bloquant temps réel détecté ; finding majeur
  P2-M1 corrigé depuis : position audible compensée et garde des deux platines en
  lecture ; P2-m1 corrigé : `SetTrackInfo`/`SetSync` et état maître/BPM portés par le
  moteur ; P2-m6 corrigé : `no_alloc` couvre un deck stretché ; P2-S1 partiellement
  traité : latences internes Signalsmith et couple maître → suiveur affichés dans l'UI ;
  mineurs P2-m3, P2-m4 et P2-m5 restants).
  Le plan historique `docs/superpowers/plans/2026-12-15-phase-2-time-stretch-sync.md`
  reste non coché.
- [x] **Sync deux decks simulés avec latence** : `tests/sync_latency.rs` rejoue
  la boucle PI de l'UI sur 60 s simulées avec deux beatgrids (128 vs 124,2 BPM)
  et des latences de stretch/ring différentes ; écart audible compensé
  < 1 ms (contre-épreuve non compensée > 20 ms).
- [x] **Persistance multi-redémarrages** : tests automatisés de 3 cycles
  sauvegarde/relecture TSV (`tests/hot_cues.rs`), de réouverture SQLite (hot
  cues, beatgrid, crates/playlists, historique) et de l'import unique TSV
  (`tests/library.rs`).
- [x] **Build Signalsmith** : `libclang` et compilateur C++ requis (documenté
  dans `README.md`/`ADR-009`) ; build local avec feature `audio`, tests et CI
  verte (run `50915001021`).

## 3. Rappel Phase 1 (reporté)

Les validations matérielles Phase 1 restent dans `docs/manual-tests.md`, section
**« Reportés — validations matérielles de la Phase 1 »** : MT-P1-02, MT-P1-03,
MT-P1-05, MT-P1-06, MT-P1-07, MT-P1-08.

## 4. Vérifications automatisées effectuées le 2026-12-18

- Commit `bc6b261` : CI GitHub Actions run **`50383789009`** — **success 8/8 jobs**
  (Format, Tests Ubuntu/Windows/macOS, Coverage, Miri, ASan, TSan).
- Validation locale sur `bc6b261` : `cargo fmt --all -- --check` OK ;
  `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` OK ;
  `cargo test --locked --all-targets --features audio,ui` **125 verts**
  (111 lib + 9 decode + 1 hot_cues + 3 no_alloc + 1 smoke) ;
  `cargo test --locked --all-targets --no-default-features` **71 verts**
  (69 lib + 1 hot_cues + 1 smoke) ;
  `cargo build --locked --release --all-targets --features audio,ui` OK.
- **Reste à vérifier plus tard** (impossible ici sans matériel/corpus ou différé) :
  tous les points non cochés des sections 1 et 2 ci-dessus et les scénarios
  `MT-P2-01` à `MT-P2-08` de `docs/manual-tests.md` non exécutés matériellement.
  En particulier : écoute réelle Key Lock/brake/scratch, latence périphérique,
  xruns 10 min, 60 FPS, ASIO/JACK, corpus réel, redémarrages multi-session, tests
  deux decks simulés avec latence. Depuis, les correctifs Phase 2 inclus dans le
  commit Phase 3 règlent P2-m5 (`BeatGrid::set_first_beat` refuse de franchir
  l'ancre suivante, test dédié) et la collision de fichier temporaire TSV de
  P2-m4 (compteur atomique) ; le chargement d'un TSV illisible reste silencieux
  (limite documentée). La migration SQLite des hot cues/beatgrid et l'import
  unique du TSV sont désormais branchés dans l'UI.

## 5. Vérifications Phase 3 impossibles ici (à faire plus tard)

- [ ] **Import réel d'un corpus de 10 000 fichiers** : durée < 2 min et base
  SQLite < 500 Mo à mesurer (les tests utilisent des fichiers factices et des
  transports simulés).
- [ ] **ID3v2.3/2.4 et pochettes sur fichiers réels** : qualité des tags, APIC et
  récupération MusicBrainz/Cover Art Archive réelle (le réseau est mocké en test).
- [ ] **OAuth Google et YouTube Data réels** : consentement navigateur, échange
  de code, refresh, recherche et playlists (PKCE/URL/échange testés avec mocks).
- [ ] **`yt-dlp` réel** : résolution d'un flux YouTube Music en sous-processus
  sans shell, erreurs réseau propres, absence de contournement DRM.
- [ ] **Écoute automix de 5 morceaux** : absence de silence/clic et transitions
  fade/cut/tempo match en lecture audio réelle ; le plan est testé et l'UI ne
  fait qu'afficher le nombre de transitions (lecture automix non branchée).
- [ ] **Protection de la clé maîtresse** : les tokens/cache sont chiffrés avec
  une clé 32 octets fournie par l'appelant ; le stockage trousseau OS n'est pas
  branché.
- [ ] **UI 60 FPS avec panneau Bibliothèque** : mesure de fluidité réelle à
  faire (aucune mesure fiable ici).
- [x] **Gestion complète des crates/playlists et glisser-déposer vers la
  bibliothèque** : renommage/suppression, membres, règles smart playlist
  éditées et validées, import des fichiers/dossiers déposés depuis la fenêtre
  (`src/ui/app.rs`, `src/library/mod.rs`, `tests/library.rs`).
- [ ] **Validation réelle multi-redémarrages du binaire** : les tests
  automatisés de réouverture TSV/SQLite et d'import unique sont verts, mais un
  redémarrage manuel complet de l'UI sur plusieurs sessions reste à exécuter.
- [x] **Audit/licences final** documenté dans `docs/licences.md` : projet MIT,
  choix MIT/Apache-2.0 pour `r-efi 7.2.0`, Apache-2.0 pour `self_cell 1.3.0`,
  aucune GPL/LGPL imposée, MPL-2.0 pour `symphonia`, notices OFL pour les
  polices ; aucun secret ni chemin absolu hors fixtures/legacy. Audit manuel
  via `cargo metadata` (`cargo-deny`/`cargo-about` non installés).
