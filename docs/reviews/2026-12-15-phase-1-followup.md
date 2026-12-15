# Revue de suivi `code-reviewer` — Phase 1 (cœur audio, UI minimale, analyse)

- **Date** : 2026-12-15
- **Phase** : Phase 1 — Cœur audio + UI minimale + analyse BPM/Key
- **Branche / commit de base** : `V2` / `0459637` (`docs: consigner le run CI final vert`, phase 0)
- **Périmètre inspecté** : corrections annoncées depuis `docs/reviews/2026-12-15-phase-1.md` — `src/audio/engine.rs`, `src/audio/backend.rs`, `src/audio/decode.rs`, `src/deck/mod.rs`, `src/analysis/stream.rs`, `src/analysis/mod.rs`, `src/ui/app.rs`, `src/dsp/limiter.rs`, `tests/no_alloc.rs`, `tests/decode.rs`, `Cargo.toml`, `src/lib.rs`, `.github/workflows/ci.yml`, `README.md`, `docs/roadmap.md`, `docs/manual-tests.md`, `docs/ARCHITECTURE.md`, `docs/ADR-002` à `ADR-008`.
- **Spécification de référence** : `docs/SPEC-V2.md` §1, §2 (12 règles absolues), §7 (anti-patterns), §8 ; `AGENTS.md`.
- **Aucun fichier de code ou de configuration n'a été modifié par cette revue** ; seul ce rapport a été créé.

## 1. Commandes exécutées et résultats

Environnement local : Windows, `rustc 1.100.1`, `cargo 1.100.1`, `cargo-llvm-cov 0.9.4`.

| Commande | Résultat |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --locked --all-targets -- -D warnings` | exit 0, aucun avertissement |
| `cargo clippy --locked --all-targets --no-default-features -- -D warnings` | exit 0 |
| `cargo clippy --locked --all-targets --no-default-features --features audio -- -D warnings` | exit 0 |
| `cargo test --locked --all-targets` | exit 0, **74 passed** (67 lib + 4 `decode` + 2 `no_alloc` + 1 `smoke`), 0 failed |
| `cargo test --locked --all-targets --no-default-features` | exit 0, **41 passed** (40 lib + 1 `smoke`) |
| `cargo test --locked --all-targets --no-default-features --features audio` | exit 0, **74 passed** |
| `cargo build --locked --release --all-targets` | exit 0 |
| `cargo llvm-cov --locked --all-targets --ignore-filename-regex '(ui/\|main\.rs)' --fail-under-lines 60` | exit 0 ; TOTAL lignes **67,71 %** (UI incluse : la regex avec `/` n'exclut pas `ui\` sous Windows) ; `audio/backend` **60,57 %**, `audio/decode` **63,11 %**, `audio/engine` **93,12 %** ; agrégat `audio/` recalculé **73,44 %** ; agrégat `analysis/` recalculé **95,49 %** (`bpm` 96,15 %, `key` 93,66 %, `mod` 87,50 %, `stream` 98,38 %, `waveform` 98,65 % en lignes) |
| Validation YAML `.github/workflows/ci.yml` (PyYAML) | YAML valide, 5 jobs : `fmt`, `test`, `coverage`, `sanitizers`, `miri` |
| `git status --short`, `git diff --check` | branche `V2`, HEAD `0459637`, diff phase 1 non commité attendu ; seuls des avertissements CRLF, aucune erreur de whitespace ; aucun fichier `legacy/` ou `target/` modifié |

**Non exécuté localement (aucun résultat inventé)** : `--all-features` (ASIO/SDK Steinberg absent, conformément à la consigne), jobs GitHub Actions réels, ASan/TSan, Miri, tests matériels/audio/UI, corpus réel de 10 morceaux, profilage 60 FPS, builds Linux/macOS.

## 2. Verdict

**APPROUVÉ POUR PUSH.**

Les 3 BLOQUANT et les 5 MAJEUR du rapport initial sont corrigés sur le fond, avec des résidus mineurs explicités ci-dessous. Aucun nouveau BLOQUANT ni MAJEUR n'a été trouvé. L'approbation porte sur le code : la règle absolue n°12 (CI verte sur le commit poussé) et les critères matériels de la phase restent à satisfaire par le run CI réel et les tests manuels.

---

## 3. Suivi des 8 findings initiaux

| ID | Statut | Preuve dans le code | Risque résiduel |
| --- | --- | --- | --- |
| **B1** — libération d'un `Consumer` dans le callback | **CORRIGÉ** | `src/audio/engine.rs:367` (`retire: Producer<Consumer<f32>>`), `:171` (`retired: Consumer<Consumer<f32>>`), `:181-185` (`drain_retired`), `:425-428` (Attach → `replace_consumer` + `retire_consumer`), `:432-435` (Stop → `take_consumer` + retire), `:444-448` (push, ou `mem::forget` si le ring est plein) ; `src/deck/mod.rs:57-68` (`replace_consumer`/`take_consumer` retournent l'ancien sans le détruire) ; `src/ui/app.rs:499` (`drain_retired` à chaque frame UI, hors callback) ; `tests/no_alloc.rs:74-91` (compte `dealloc`, Attach + Stop sans désallocation, puis `drain_retired` hors callback) | `Deck::attach` (`src/deck/mod.rs:49-53`) et `Deck::stop` (`:85-88`) restent publics et détruisent encore un `Consumer` ; le moteur ne les appelle pas, mais l'API reste un piège temps réel. Le test ne couvre pas un `Attach` qui remplace un consommateur déjà vivant. En cas de saturation du ring de retrait (64 entrées), `mem::forget` fuit volontairement un ring buffer. |
| **B2** — taux du moteur découplé du master | **CORRIGÉ** | `src/audio/backend.rs:199-206` (`start_output(..., build_engine: FnOnce(u32) -> (Engine, EngineHandle)) -> Result<(AudioOutput, EngineHandle)>`), `:210-220` (config réelle du périphérique master, `sample_rate = config.sample_rate`), `:248` (`build_engine(sample_rate)`), `:301-311` (retourne `AudioOutput` + `EngineHandle`) ; `src/ui/app.rs:135-150` (utilise `output.sample_rate()` et le handle retourné), `:178` (`spawn_decoder(..., self.sample_rate, ...)`); `src/audio/engine.rs:616-619` (latence limiteur calculée au taux moteur) | Pas de test automatisé du câblage `start_output` (il faudrait un périphérique réel) ; la cohérence repose sur l'inspection et `MT-P1-02`. Le cue doit partager le taux du master, sinon `start_output` échoue volontairement (`backend.rs:232-239`). |
| **B3** — analyse offline en RAM et résultats périmés | **CORRIGÉ** | `src/analysis/stream.rs:17-102` (`StreamingAnalyzer` par blocs, accumulateurs bornés) ; `src/audio/decode.rs:146-212` (`analyze_file` paquet par paquet, plus de `native: Vec` ni de second `output: Vec`) ; `src/ui/app.rs:205-217` (thread `seamless-analysis`), `:219-234` (génération : résultat périmé ignoré), `:171-196` (`same_path` : pas de réanalyse du même chemin), `:264-267` (Cue ne relance pas l'analyse si elle existe) | Les analyses en cours ne sont pas annulées : elles continuent décodage/FFT jusqu'au bout, seul le résultat est jeté. Des chargements rapides peuvent lancer plusieurs analyses concurrentes (mémoire désormais bornée, CPU/IO non). `decode_file` reste public et charge encore la piste entière, mais il est documenté pour les tests/fichiers courts et n'est plus utilisé par l'UI (`ADR-004:26`). |
| **M1** — underruns deck, overflows/underruns cue non comptés | **CORRIGÉ** | `src/audio/engine.rs:78-81` (`deck_underruns`, `cue_overflows`, `cue_underruns`, `device_errors`), `:125-163` (`report_*`/getters), `:522-524` (underruns deck exposés après chaque rendu) ; `src/audio/backend.rs:366-370` (overflow cue compté une fois par bloc), `:373-396` (underrun cue compté une fois par callback, pas par échantillon) ; `src/ui/app.rs:481-491` (affichage UI) ; `docs/ADR-006-rtrb.md:23-25` (comportement corrigé) | Le ring cue n'est pas prérempli : au démarrage, le stream cue peut compter un underrun avant que le master ait produit, même à l'arrêt. Deux devices indépendants peuvent dériver (même taux nominal) ; les compteurs le détectent mais aucun resampling/clock sync n'est fait en Phase 1. `xruns` ne compte plus que les layouts de callback invalides, pas les underruns deck ; l'UI affiche les deux. |
| **M2** — course stéréo et `sleep()` dans le décodeur | **CORRIGÉ** | `src/deck/mod.rs:157-166` (`slots() >= 2` puis paire L/R), `:203-214` (test trame partielle non consommée) ; `src/audio/decode.rs:354-371` (push par paires, `park_timeout` au lieu de `thread::sleep`) ; `src/audio/backend.rs:399-410` (push cue par paires), `:373-396` (pop cue par paires) | `park_timeout(1 ms)` reste une attente temporisée avec polling ; aucun `unpark` ne réveille le décodeur, donc l'anti-pattern §7 n'est atténué que partiellement. Aucun `thread::sleep` ne subsiste dans le chemin décodeur. |
| **M3** — moteur mort et état UI après échec de sortie | **CORRIGÉ** | `src/audio/backend.rs:199-206` (le handle n'est retourné qu'après construction réussie) ; `src/ui/app.rs:124-163` (`start_audio` remet decks/path/analyse/erreurs à zéro, conserve un `orphan_engine` si `start_output` échoue) ; `:165-170` (chargement refusé sans sortie) ; `:236-283` (erreurs de commandes UI affichées) ; `:61-66` (arrêt du décodeur) | `DeckAction::Cue` écrase le statut avec « cue au début » même si `load_deck` a échoué (`app.rs:264-267`) ; un chargement échoué laisse l'ancien `path`/`analysis` affiché alors que le décodeur a été arrêté (`app.rs:173-202`). L'UI n'a pas de test unitaire (smoke seulement). |
| **M4** — scénarios manuels obsolètes/incohérents | **CORRIGÉ** | `docs/manual-tests.md:52,62` (features par défaut, plus de `--all-features`), `:89` (GUI egui), `:216-217` (74 tests avec `app`, 41 sans features ; 74 avec `audio`), `:262` (master seul, volumes deck non exposés), `:280` (BPM ≥ 95 %), `:290-300` (buffer/loop explicitement non exécutables), `:352-359` (statuts honnêtes) ; `docs/roadmap.md:17` (plus de `--all-features`), `:32-43` (buffer, formats, beatgrid, CI en attente) | `manual-tests.md:67` (MT-P0-04) annonce encore « 3 passed » alors que `cargo test --all-targets` donne désormais 74 avec les features par défaut. `roadmap.md:33` marque le décodage de tous les formats sans la nuance « fixtures WAV seulement » présente dans `README.md:32` et `ADR-004:27`. |
| **M5** — sanitizers/Miri limités aux modules purs | **CORRIGÉ** | `Cargo.toml:11-17` (features `audio`/`ui`/`app` séparées), `src/lib.rs:12-16` ; `.github/workflows/ci.yml:111` (sanitizers `--no-default-features --features audio --all-targets`), `:128` (Miri `--no-default-features`) ; `docs/ADR-002-sanitizers.md:13-16`, `docs/ARCHITECTURE.md:104` (limite Miri documentée) | Miri n'exerce toujours ni `audio`, ni `decode`, ni `no_alloc` (FFI cpal/eframe), ce qui est désormais documenté ; ASan/TSan couvrent le moteur, le décodage et les threads. Les fixtures d'analyse (576 000 échantillons dans `tests`/`analysis`) restent exécutées sous Miri et peuvent dépasser le timeout de 30 min. CI réelle, sanitizers et Miri non exécutés localement. |

### 3.1 Détails B1 — vérification du chemin temps réel

- `Engine::drain_commands` (`src/audio/engine.rs:421-440`) traite `Attach` via `replace_consumer` puis pousse l'ancien `Consumer` dans `retire` (`:425-428`) ; `Stop` via `take_consumer` puis retire (`:432-435`). Aucun `drop` de `Consumer` n'est présent dans ces branches.
- `Engine::retire_consumer` (`:442-448`) pousse dans le ring SPSC ; si le ring est plein, `mem::forget` évite la désallocation dans le callback. C'est un choix explicite, commenté dans le code.
- `EngineHandle::drain_retired` (`:180-185`) est appelé au début de chaque frame UI (`src/ui/app.rs:499`), donc hors callback.
- `tests/no_alloc.rs:59-71` compte allocations et désallocations sur 1 000 rendus ; `:73-91` couvre Attach + Stop avec producteur déjà détruit, vérifie zéro `dealloc` dans le callback, puis vérifie qu'il y a bien une désallocation après `drain_retired`.
- **Limite du test** : le second test attache une seule fois puis Stop ; il ne teste pas le remplacement d'un consommateur encore vivant (deuxième `Attach`). Le code emprunte le même chemin `retire_consumer`, mais une régression sur `replace_consumer` ne serait pas détectée.

### 3.2 Détails B2 — taux réel

- `start_output` sélectionne le périphérique master, lit `default_output_config()`, vérifie `SampleFormat::F32`, puis construit le moteur avec `config.sample_rate` (`backend.rs:210-220`, `:248`). Le handle n'est retourné qu'après construction/démarrage des streams (`:301-311`).
- L'UI n'appelle plus `default_sample_rate` pour construire le moteur ; elle récupère `output.sample_rate()` (`app.rs:142`) et l'utilise pour `spawn_decoder` (`:178`). `default_sample_rate` reste public mais n'est plus utilisé par l'UI.
- La latence du limiteur est calculée dans `Limiter::new(sample_rate)` (`src/dsp/limiter.rs:22-31`) ; le test `limiter_latency_uses_the_engine_rate` (`engine.rs:616-619`) vérifie 144 frames à 96 kHz.
- **Non couvert automatiquement** : le fait que `start_output` transmette bien le taux du master au moteur (nécessite un device réel). À vérifier en `MT-P1-02` (statut affiché avec le taux).

### 3.3 Détails B3 — streaming et générations

- `analyze_file` (`src/audio/decode.rs:146-212`) ouvre le fichier, décode paquet par paquet, convertit en mono, pousse dans `StreamingAnalyzer`, puis `finish()`. Il ne conserve ni `native`, ni `output`, ni `mono` complet : seuls les accumulateurs de l'analyseur persistent.
- `StreamingAnalyzer` (`src/analysis/stream.rs:17-102`) conserve l'enveloppe d'attaques (1 valeur / 512 échantillons), le chromagramme (12 valeurs), les pics de waveform (1 par seconde), l'énergie et les compteurs. La beatgrid est générée sur la durée et plafonnée à 4 096 temps (`:123-127`).
- L'UI incrémente `analysis_generation` à chaque nouvelle analyse (`app.rs:192-195`) et ignore tout message dont la génération ne correspond plus (`:219-234`). Un même chemin avec analyse existante ne relance pas l'analyse (`:171-172`, `:192`).
- `DeckAction::Cue` recharge le décodeur depuis le début mais ne relance pas l'analyse si le chemin et l'analyse sont déjà présents (`:264-267`).
- **Résidu** : pas de flag d'annulation dans `analyze_file` ; le thread va au bout. `decode_file` reste une API de décodage complet, mais n'est plus utilisée par l'UI et est documentée comme réservée aux tests/fichiers courts.

---

## 4. Nouveaux findings

Aucun nouveau **BLOQUANT** ni **MAJEUR**.

### MINEUR

#### [MINEUR] N1 — `analyze_file` accepte un taux d'échantillonnage nul et peut faire exploser la waveform

- **Fichiers / lignes** : `src/audio/decode.rs:185-188` (`source_rate = spec.rate()`, aucune vérification), `src/analysis/stream.rs:44-48` (`sample_rate.max(1)`), `src/analysis/stream.rs:87-89` (`second_samples >= sample_rate` déclenche `flush_waveform_second`).
- **Constat** : `decode_file` rejette explicitement `source_rate == 0` (`decode.rs:125`), mais `analyze_file` ne le fait pas. Si un fichier malformé expose un taux nul, `StreamingAnalyzer::new(0)` le remplace par 1 Hz : `flush_waveform_second` est alors appelé à chaque échantillon et `waveform` stocke un `WaveformPeak` (4 × f32) par échantillon, soit une mémoire proportionnelle au nombre d'échantillons — le défaut B3 réapparaît sur ce cas limite.
- **Impact** : OOM possible sur un fichier corrompu/malveillant, alors que le chemin normal est streamé.
- **Correction attendue** : rejeter `spec.rate() == 0` dans `analyze_file` (et valider `target_rate != 0` dans `spawn_decoder`/`LinearResampler`), avec un test d'erreur.

#### [MINEUR] N2 — Les analyses en vol ne sont pas annulées

- **Fichiers / lignes** : `src/ui/app.rs:205-217` (un thread par analyse), `src/audio/decode.rs:146-212` (aucun flag d'arrêt), `src/ui/app.rs:219-234` (générations).
- **Constat** : les générations empêchent l'application d'un résultat périmé, mais l'ancien thread continue de décoder et de calculer la FFT jusqu'au bout. Des chargements rapides de plusieurs pistes peuvent lancer plusieurs analyses concurrentes ; la mémoire est bornée, mais le CPU et les I/O ne le sont pas.
- **Impact** : contention CPU/disque et latence de l'UI lors de chargements en rafale ; travail inutile.
- **Correction attendue** : passer un `Arc<AtomicBool>`/la génération à `analyze_file` et interrompre la boucle de paquets si périmé, ou sérialiser les analyses dans une file de travail avec annulation.

#### [MINEUR] N3 — Underrun cue compté au démarrage, ring non prérempli

- **Fichiers / lignes** : `src/audio/backend.rs:287-292` (master `play` puis cue `play`), `:366-370` (le cue n'est poussé qu'après le rendu master), `:373-396` (le callback cue compte un underrun si le ring est vide).
- **Constat** : au démarrage, le callback cue peut s'exécuter avant que le callback master ait poussé des trames ; `cue_underruns` s'incrémente alors que le système est simplement en train de démarrer. La correction attendue de M1 (« préremplir/synchroniser le démarrage du cue ») n'est pas implémentée.
- **Impact** : compteur cue non nul à l'arrêt/au démarrage, ce qui peut faire croire à un défaut audio ; `MT-P1-02` attend un compteur à zéro en lecture normale.
- **Correction attendue** : préremplir le ring cue avec du silence avant `cue_stream.play()`, démarrer le cue après le master avec un drapeau « premières trames », ou ne compter les underruns qu'après la première trame master.

#### [MINEUR] N4 — `Deck::attach`/`Deck::stop` restent des méthodes publiques qui détruisent un `Consumer`

- **Fichiers / lignes** : `src/deck/mod.rs:49-53` (`attach` remplace `self.consumer`), `:85-88` (`stop` fait `self.consumer = None`).
- **Constat** : le moteur utilise désormais `replace_consumer`/`take_consumer`, mais ces deux méthodes publiques conservent le comportement dangereux. Un futur appel depuis le callback reproduirait B1.
- **Impact** : risque de régression temps réel par erreur d'utilisation ; aucune protection du compilateur.
- **Correction attendue** : rendre `attach`/`stop` privées ou `#[cfg(test)]`, ou les faire retourner l'ancien `Consumer` pour que l'appelant le libère hors callback ; documenter l'interdiction dans la Rustdoc.

#### [MINEUR] N5 — Le test `no_alloc` ne couvre pas `Attach` remplaçant un consommateur vivant

- **Fichiers / lignes** : `tests/no_alloc.rs:73-91`.
- **Constat** : le scénario B1 initial (rechargement de piste : `Attach` remplace l'ancien `Consumer`) n'est pas testé ; le test attache une seule fois puis `Stop`.
- **Impact** : une régression dans `replace_consumer`/`retire_consumer` ne serait pas détectée par la CI.
- **Correction attendue** : ajouter un second `Attach` avec producteur/consommateur vivants, vérifier zéro `alloc`/`dealloc` dans le callback, puis `drain_retired` hors callback.

#### [MINEUR] N6 — `manual-tests.md` MT-P0-04 annonce encore 3 tests

- **Fichiers / lignes** : `docs/manual-tests.md:67`.
- **Constat** : avec les features par défaut (`app`), `cargo test --all-targets` exécute 74 tests, pas 3. Le scénario phase 0 est devenu inexact.
- **Impact** : un utilisateur qui suit MT-P0-04 croit à un échec ou à une régression.
- **Correction attendue** : indiquer `cargo test --all-targets --no-default-features` (41 tests) pour le scénario phase 0, ou mettre à jour le résultat attendu à 74.

#### [MINEUR] N7 — ADR-003 décrit les erreurs de stream comme des xruns

- **Fichiers / lignes** : `docs/ADR-003-cpal.md:25`.
- **Constat** : le code route les erreurs de callback vers `device_errors` (`src/audio/backend.rs:266,283`, `src/audio/engine.rs:136-138`), pas vers `xruns`. L'ADR dit « les erreurs de stream alimentent un compteur atomique d'xruns ».
- **Impact** : documentation de référence imprécise pour l'exploitation des compteurs.
- **Correction attendue** : remplacer par `device_errors` et distinguer `xruns` (layout de callback invalide) des underruns deck/cue.

#### [MINEUR] N8 — Statut UI trompeur après échec de chargement ou de Cue

- **Fichiers / lignes** : `src/ui/app.rs:173-202` (`stop()` puis erreur de `spawn_decoder` sans effacer `path`/`analysis`), `:264-267` (Cue écrit « cue au début » après `load_deck`).
- **Constat** : si un nouveau chargement échoue, l'ancien chemin et l'ancienne waveform restent affichés alors que le décodeur a été arrêté ; si Cue échoue, le statut affiche néanmoins un succès (l'erreur reste dans `deck.error`).
- **Impact** : UI trompeuse sur l'état réel de la platine, surtout après une erreur de fichier ou une sortie audio absente.
- **Correction attendue** : effacer `path`/`analysis` au début du chargement ou en cas d'échec, et ne poser le statut « cue au début » que si `load_deck` a réussi.

### SUGGESTION

#### [SUGGESTION] S1 — Risque de timeout Miri sur les fixtures d'analyse

- **Fichiers / lignes** : `.github/workflows/ci.yml:113-128`, `src/analysis/stream.rs:242-255`, `tests/decode.rs:86-95`.
- **Suggestion** : Miri (`--no-default-features`) exécute encore les tests d'analyse qui synthétisent 576 000 échantillons (12 s à 48 kHz) et les FFT. Le timeout est de 30 min ; le run réel n'a pas été observé. Réduire les fixtures sous `cfg(miri)`, ou exclure les tests lourds de Miri, puis vérifier le run CI.

#### [SUGGESTION] S2 — Matrice de features et seuils de couverture

- **Fichiers / lignes** : `.github/workflows/ci.yml:31-59` (job `test` par défaut uniquement), `:61-85` (seuil global 60 %).
- **Suggestion** : ajouter au job `test` les commandes `--no-default-features` et `--no-default-features --features audio` (déjà vertes localement) pour éviter les régressions de gating ; ajouter un contrôle de couverture par répertoire (`audio/`, `analysis/`) et, si le MSRV 1.95 doit être garanti, un job MSRV court. `cargo-llvm-cov` est désormais épinglé en 0.9.4, ce qui répond au premier point de S1 initial.

---

## 5. Vérifications explicites demandées

| Point | Statut | Détail |
| --- | --- | --- |
| Aucune allocation/désallocation dans le callback | **CONFORME sur le chemin actuel** | `tests/no_alloc.rs` compte `alloc`/`realloc`/`dealloc` par thread et couvre 1 000 rendus + Attach/Stop ; `Engine::render` ne contient ni `Vec::push`, ni `Box`, ni `drop` de `Consumer`. Réserve : `Attach` remplaçant un consommateur vivant non testé (N5). |
| Aucun lock/log/IO dans le callback | **CONFORME** | `Engine::render`, `Deck::render`, `Limiter::process`, `process_master_callback` et `process_cue_callback` n'utilisent que des atomics, `rtrb` et des buffers préalloués ; aucun log ni I/O. |
| Aucun `sleep` dans le chemin décodeur | **CONFORME au sens littéral** | Plus aucun `thread::sleep` ; `push_samples` utilise `park_timeout(1 ms)` (`decode.rs:354-371`), hors callback. Résidu : polling temporisé sans `unpark` (M2). |
| Ring de retrait vidé hors callback | **CONFORME** | `EngineHandle::drain_retired` (`engine.rs:180-185`) est appelé dans `SeamlessApp::ui` (`app.rs:499`), jamais dans `Engine::render`. |
| Pas de perte de trames stéréo | **CONFORME** | Deck : `slots() >= 2` puis paire (`deck/mod.rs:157-166`) ; cue : `push_cue`/`process_cue_callback` par paires (`backend.rs:373-410`) ; décodeur : `push_samples` par paires (`decode.rs:354-371`) ; test trame partielle (`deck/mod.rs:203-214`). |
| Compteurs cohérents | **CONFORME avec résidu** | `deck_underruns`, `cue_overflows`, `cue_underruns`, `device_errors` exposés et affichés (`app.rs:481-491`) ; comptage par bloc/callback. Résidu : underrun cue de démarrage (N3), dérive de deux devices indépendants. |
| Taux moteur = taux master | **CONFORME par inspection** | Moteur construit avec `config.sample_rate` du master (`backend.rs:210-248`) ; UI utilise `output.sample_rate()` (`app.rs:142`) et le même taux pour les décodeurs (`:178`). Pas de test automatisé du câblage réel. |
| Analyse sans pic RAM proportionnel à la durée | **CONFORME** | `analyze_file` décode paquet par paquet ; `StreamingAnalyzer` ne garde que onset/chroma/waveform/énergie. Résidu : `decode_file` reste complet mais hors UI (tests/fichiers courts) ; cas `rate == 0` (N1). |
| Générations d'analyse | **CONFORME** | `AnalysisMessage.generation` + `DeckUi.analysis_generation` (`app.rs:28-32`, `:219-234`) ; résultat périmé ignoré. |
| Limiteur cue | **CONFORME** | `Engine.cue_limiter` (`engine.rs:364`, `:393`), traitement (`:501-502`) ; test deck B (`:586-613`) vérifie cue non nul et ≤ ceiling. |
| Features/CI | **CONFORME sur configuration** | `audio`/`ui` séparées (`Cargo.toml:11-17`), sanitizers `--features audio` (`ci.yml:111`), Miri pur documenté (`ci.yml:128`, `ADR-002:13-16`) ; CI réelle non exécutée. |
| Docs honnêtes | **CONFORME avec nits** | Pas de validation matérielle affirmée : `README.md:10`, `roadmap.md:29`, `manual-tests.md:284,300,314,335` ; statuts CI en attente. Nits : MT-P0-04 (N6), ADR-003 xruns (N7), formats `roadmap.md:33`. |

## 6. Limites non vérifiables en CI (et non validées par cette revue)

- **Matériel audio réel et backends** : ASIO (SDK Steinberg absent ; `--all-features` non compilé conformément à la consigne), CoreAudio, ALSA, JACK, WASAPI ; sélection réelle de périphériques et sorties master/cue simultanées sur deux devices physiques.
- **Latence < 10 ms** et buffers 64/128/256 : non mesurés ; le buffer reste celui du périphérique (`roadmap.md:32`, `ADR-003:27`).
- **Zéro xrun sur 10 minutes** : non mesuré ; dépend du matériel, des horloges master/cue et de la dérive entre devices.
- **Corpus réel de 10 morceaux** : précision BPM ≥ 95 % et tonalité ≥ 80 % non mesurées ; seuls des signaux synthétiques sont testés (`MT-P1-05` non exécuté).
- **Waveforms ≥ 60 FPS sur 5 minutes** : non mesurées ; compteur FPS présent, aucun profilage graphique.
- **ASan/TSan/Miri et CI GitHub réelle** : non exécutés localement ; configuration inspectée seulement. Le risque de timeout Miri (S1) et le comportement des runners Linux/macOS restent à confirmer.
- **Validation utilisateur de fin de phase** : non effectuée ; aucun critère matériel/corpus/60 FPS n'est déclaré validé par ce rapport.

## 7. Conclusion

Les corrections B1, B2, B3 et M1 à M5 sont réellement présentes dans le code, pas seulement annoncées. Le chemin temps réel ne désalloue plus de `Consumer` ; le moteur est construit au taux réel du master ; l'analyse est streamée ; les compteurs sont exposés ; les paires stéréo sont protégées ; l'échec de sortie est géré ; les features et la CI sont séparées ; le cue est limité. Les résidus relèvent de la robustesse (annulation d'analyse, préremplissage cue, cas `rate == 0`, API `Deck`, tests), de la documentation (MT-P0-04, ADR-003) et de la validation CI/matérielle — aucun ne remet en cause les règles absolues sur le chemin nominal.

**Verdict final : APPROUVÉ POUR PUSH**, sous réserve d'un run CI vert sur le commit poussé et de la validation manuelle des critères matériels.
