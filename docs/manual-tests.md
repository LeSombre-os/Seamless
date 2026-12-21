# Tests manuels — Seamless V2

## Périmètre

Ce document couvre les **phases 0 et 1** : fondations du projet Rust, chaîne d'outils, archive de la v1.2.1, hygiène Git, CI, puis moteur audio, UI et analyse. Les scénarios des phases 2 à 6 seront ajoutés au moment de leur implémentation (voir la dernière section).

Tous les scénarios se déroulent à la racine du dépôt, sur la branche `V2`, dans PowerShell sous Windows 10/11 x64. Les commandes `cargo` sont identiques sous Linux et macOS.

## Prérequis généraux

- Git installé et dépôt cloné.
- **Rust stable** : installer via `rustup` (rustup-init) avec la toolchain hôte MSVC (`stable-x86_64-pc-windows-msvc`).
- **Build Tools for Visual Studio 2022** : installer la charge de travail « Développement Desktop en C++ » et le Windows SDK (nécessaires à l'édition de liens MSVC).
- Composants `rustfmt` et `clippy` installés (`rustup component add rustfmt clippy`).
- Aucun `cargo build` ni `cargo test` en cours pendant les vérifications Git.
- Pour le scénario CI : accès au dépôt GitHub et workflow `.github/workflows/ci.yml` présent.

## MT-P0-01 — Chaîne d'outils Windows

**Prérequis** : Rust et Build Tools installés.

```powershell
rustup --version
rustc --version
cargo --version
rustup show
rustup component list --installed
```

**Résultat attendu** :

- `rustc` et `cargo` répondent avec une version stable.
- `rustup show` indique une toolchain active `stable-x86_64-pc-windows-msvc`.
- `rustfmt` et `clippy` figurent dans les composants installés.
- L'édition de liens MSVC est validée par la compilation en MT-P0-05.

## MT-P0-02 — Formatage

**Prérequis** : MT-P0-01 validé.

```powershell
cargo fmt --all -- --check
```

**Résultat attendu** : code de sortie `0`, aucune différence affichée. Un fichier mal formaté fait échouer la commande et doit être corrigé avec `cargo fmt --all`.

## MT-P0-03 — Clippy sans avertissement

**Prérequis** : MT-P0-01 validé.

```powershell
cargo clippy --all-targets -- -D warnings
```

**Résultat attendu** : compilation terminée, code de sortie `0`, aucun avertissement. Toute remarque Clippy est traitée comme une erreur (`-D warnings`).

## MT-P0-04 — Tests

**Prérequis** : MT-P0-01 validé.

```powershell
cargo test --all-targets
```

**Résultat attendu** :

- `74 passed; 0 failed` avec les features par défaut (67 tests unitaires, 4 tests de décodage, 2 tests sans allocation, 1 smoke) ; 41 avec `--no-default-features`.
- Code de sortie `0`.
- Aucun test ignoré.

## MT-P0-05 — Build release

**Prérequis** : MT-P0-04 validé.

```powershell
cargo build --release
```

**Résultat attendu** : compilation complète, code de sortie `0`, binaire présent dans `target/release/seamless.exe` (ou `target/release/seamless` sous Linux/macOS). L'édition de liens MSVC valide au passage l'installation des Build Tools.

## MT-P0-06 — Exécution du binaire

**Prérequis** : MT-P0-05 validé.

```powershell
cargo run
```

**Résultat attendu** : la fenêtre egui « Seamless V2 » s'ouvre avec l'interface de la Phase 1 ; la fermer termine le programme avec le code 0.

## MT-P0-07 — Archive `legacy/v1.2.1/` présente et complète

**Prérequis** : branche `V2` avec l'archive ajoutée à l'index ou commitée.

```powershell
$required = @(
  'legacy/v1.2.1/app/engine.py',
  'legacy/v1.2.1/app/server.py',
  'legacy/v1.2.1/app/beats.py',
  'legacy/v1.2.1/app/library.py',
  'legacy/v1.2.1/app/state.py',
  'legacy/v1.2.1/app/queue_rules.py',
  'legacy/v1.2.1/app/ytdl.py',
  'legacy/v1.2.1/app/output_alsa.py',
  'legacy/v1.2.1/app/output_sd.py',
  'legacy/v1.2.1/app/prep.py',
  'legacy/v1.2.1/app/static/index.html',
  'legacy/v1.2.1/tests'
)
$required | ForEach-Object { "$_ : $(Test-Path $_)" }
(Get-ChildItem legacy/v1.2.1 -Recurse -File | Measure-Object).Count
(git ls-files legacy/v1.2.1 | Measure-Object -Line).Lines
(git diff 341929b -M --summary | Select-String 'rename ' | Measure-Object).Count
```

**Résultat attendu** :

- Les 12 entrées affichent `True`.
- Le dossier contient **49 fichiers**.
- `git ls-files` retourne **49** fichiers suivis (après `git add` de l'archive).
- `git diff 341929b -M --summary` détecte **47 renommages à 100 %**. Les 2 autres fichiers de l'archive (`AGENTS.md` et `README.md`) sont détectés comme de nouveaux fichiers car leurs chemins racine ont été remplacés par les versions V2 ; leur contenu dans `legacy/v1.2.1/` est identique à celui de `341929b`.

## MT-P0-08 — `main` n'a pas bougé

**Prérequis** : remote `origin` accessible.

```powershell
git fetch origin
git rev-parse main
git rev-parse origin/main
git log -1 --format='%h %s' main
```

**Résultat attendu** :

- `git rev-parse main` et `git rev-parse origin/main` retournent tous deux `341929b62850c06c00ba14b35fd810848a1fd7ec`.
- Le dernier commit de `main` est `341929b v1.2.1`.
- Aucun commit local sur `main` : la branche n'a pas été modifiée depuis `341929b`.

Si l'une de ces valeurs diffère, **arrêter** : la stratégie de dépôt (`docs/ADR-001-strategie-depot.md`) est violée et doit être examinée avant de continuer.

## MT-P0-09 — Aucun secret ni binaire de build dans le diff

**Prérequis** : modifications de la Phase 0 indexées (`git add`), pas encore poussées.

```powershell
git status --short
git diff --cached --name-only
git diff --cached --stat
git check-ignore -v target
git ls-files | Select-String -Pattern '(^|/)(target|data|downloads)/|\.env$|\.pdb$|\.dSYM$'
git diff --cached | Select-String -Pattern 'BEGIN (RSA|OPENSSH|EC) PRIVATE KEY|ghp_[A-Za-z0-9]{20,}|github_pat_|AKIA[0-9A-Z]{16}|sk-[A-Za-z0-9_-]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}'
```

**Résultat attendu** :

- `git status --short` ne montre ni `target/`, ni `data/`, ni `downloads/`, ni `.env`.
- `git check-ignore -v target` affiche la règle `.gitignore` qui ignore `target/` (ligne `/target/`).
- La recherche de fichiers sensibles ne retourne rien.
- La recherche de secrets dans le diff indexé ne retourne rien.
- Le diff ne contient que du code source, des tests, de la documentation et les fichiers de configuration attendus (`.github/`, `.gitignore`, `.gitattributes`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `src/`, `tests/`, `docs/`, `legacy/`).
- Les seuls binaires versionnés sont les ressources graphiques de l'archive (`*.png`, `*.ico`) ; aucun modèle ONNX n'est ajouté sans Git LFS.

## MT-P0-10 — CI verte sur les 3 OS et sanitizers

**Prérequis** :

- `.github/workflows/ci.yml` présent et commité sur `V2`.
- Branche `V2` poussée sur `origin`.
- GitHub Actions activé sur le dépôt.
- `gh` authentifié (optionnel ; l'interface web suffit).

```powershell
Test-Path .github/workflows/ci.yml
git push origin V2
gh run list --branch V2 --limit 5
```

Puis ouvrir le run le plus récent dans GitHub Actions, ou :

```powershell
$runId = gh run list --branch V2 --limit 1 --json databaseId --jq '.[0].databaseId'
gh run view $runId --log
```

**Résultat attendu** :

- `Test-Path` retourne `True`.
- Le workflow se déclenche sur le push de `V2`.
- Les jobs suivants sont **tous verts** :
  - `Format` (Ubuntu) : `cargo fmt --all -- --check` ;
  - `Test (ubuntu-latest)`, `Test (macos-15-intel)`, `Test (windows-latest)` : Clippy `-D warnings`, tests, build release ;
  - `Sanitizer (address)` et `Sanitizer (thread)` (Ubuntu, nightly) ;
  - `Miri` (Ubuntu, nightly).
- **UBSan** n'est pas exposé par `rustc` ; la couverture UB est assurée par Miri et les contrôles d'overflow (`ADR-002`).
- Aucun job annulé, aucun job en échec, aucun job bloqué en attente.
- Le commit poussé est exactement celui qui a été vérifié localement en MT-P0-02 à MT-P0-06.

## Phase 1 — Cœur audio, UI et analyse

### MT-P1-01 — Compilation, tests et absence d'allocation

**Prérequis** : MT-P0-01 validé, dépendances système Linux installées si applicable.

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo test --all-targets --no-default-features
cargo build --release
```

**Résultat attendu** :

- fmt et clippy sans avertissement.
- Avec les features par défaut : 74 tests verts (67 unitaires, 4 décodage, 2 no_alloc, 1 smoke).
- Sans features par défaut : 41 tests verts (40 unitaires + 1 smoke) ; `--features audio` couvre le moteur et le décodage (74 tests).
- `tests/no_alloc.rs` confirme zéro allocation sur 1000 rendus de 512 samples.
- Le binaire release se construit sans erreur.

### MT-P1-02 — Démarrage de la sortie audio et lecture de formats

**Prérequis** : un périphérique de sortie stéréo f32 est disponible.

1. Lancer `cargo run`.
2. Choisir le backend et le périphérique master, puis « Démarrer la sortie ».
3. Charger successivement un WAV, un MP3, un FLAC, un AIFF, un OGG et un M4A.
4. Lire chaque piste avec Play, puis Pause et Stop.

**Résultat attendu** :

- La sortie démarre et le statut affiche le backend, le taux et le périphérique.
- Les six formats sont décodés ; un format non pris en charge affiche une erreur sans panic.
- Play/Pause/Stop réagissent ; le compteur d'underruns reste à zéro en lecture normale.
- Le cue au début recharge la piste depuis le début (placeholder Phase 1).

### MT-P1-03 — Deux decks, crossfader, EQ et filtre

**Prérequis** : MT-P1-02 validé, deux pistes chargées.

1. Lire les decks A et B simultanément.
2. Balayer le crossfader de A à B avec les courbes Smooth, Scratch et Dip.
3. Couper successivement Low, Mid et High sur chaque deck ; vérifier le kill complet.
4. Balayer le filtre bipolaire de -1 à +1 et la résonance de 0 à 1.
5. Activer puis désactiver Thru.

**Résultat attendu** :

- Aucun clic brutal ni discontinuité audible aux extrémités du crossfader.
- Les kills coupent réellement la bande concernée ; le retour à 0 dB restaure le signal.
- Le filtre atténue les aigus (négatif) ou les graves (positif) sans saturation.
- Thru ignore le crossfader et additionne les deux decks.

### MT-P1-04 — Limiteur brickwall

**Prérequis** : MT-P1-02 validé.

```powershell
cargo test limiter -- --nocapture
```

Puis, dans l'UI, pousser master au gain maximal (les volumes de deck ne sont pas exposés en Phase 1) avec un sweep sinusoïdal.

**Résultat attendu** :

- Les tests vérifient un ceiling de -0,3 dBFS, une latence de 72 frames à 48 kHz et l'absence de dépassement sur impulse et sinusoïde 4×.
- Aucune sortie master ne dépasse -0,3 dBFS, même pendant l'attaque.
- Aucun écrêtage numérique audible.

### MT-P1-05 — BPM et tonalité sur corpus de 10 morceaux

**Prérequis** : 10 morceaux annotés (BPM et tonalité de référence) disponibles localement.

1. Charger chaque morceau et attendre la fin de l'analyse.
2. Comparer le BPM affiché à la référence (tolérance ±0,5 BPM, half/double accepté).
3. Comparer la tonalité et le Camelot à la référence.

**Résultat attendu** :

- BPM correct sur au moins 9,5/10 morceaux (≥ 95 %).
- Tonalité correcte sur au moins 8/10 morceaux (≥ 80 %).
- Aucune analyse ne bloque l'UI.

**Statut** : non exécuté, corpus réel absent du dépôt. Les tests automatisés couvrent des signaux synthétiques 128/90 BPM et des accords C/A mineur.

### MT-P1-06 — Latence et xruns sur 10 minutes

**Prérequis** : matériel audio réel et pilote du backend.

1. (Non exécutable en Phase 1) le buffer 64/128/256 n'est pas encore exposé.
2. (Non exécutable en Phase 1) la lecture en boucle est un placeholder non audible.
3. Relever la latence aller-retour et le compteur d'xruns.

**Résultat attendu** :

- Latence < 10 ms pour au moins une configuration supportée.
- Zéro xrun sur 10 minutes avec le buffer retenu.
- Aucun drop audio, aucune allocation dans le callback.

**Statut** : non exécuté. Le choix de buffer n'est pas encore exposé dans l'UI ; la Phase 1 utilise le buffer du périphérique.

### MT-P1-07 — Waveforms à 60 FPS

**Prérequis** : MT-P1-02 validé.

1. Charger deux pistes longues et lancer la lecture.
2. Observer le compteur FPS pendant 5 minutes.

**Résultat attendu** :

- Moyenne ≥ 60 FPS, sans chute durable pendant les interactions.
- Les waveforms restent colorisées low/mid/high et l'overview est cliquable.

**Statut** : non exécuté ; le compteur FPS est affiché dans l'UI.

### MT-P1-08 — ASIO et JACK

**Prérequis** : SDK Steinberg pour ASIO, serveur JACK pour JACK, matériel compatible.

```powershell
$env:CPAL_ASIO_DIR = "C:\chemin\vers\asio-sdk"
cargo build --features asio
```

```bash
cargo build --features jack
```

**Résultat attendu** :

- Compilation et démarrage avec le backend demandé.
- Lecture master/cue sans xrun sur le matériel.
- En l'absence de SDK/pilote, le backend est indisponible avec un message clair, sans panic.

**Statut** : non exécuté ; ASIO/JACK ne sont pas compilés par la CI par défaut.

## Critère de sortie de la Phase 0

La Phase 0 est validée lorsque :

- [ ] MT-P0-01 à MT-P0-06 passent sur la machine Windows de développement.
- [ ] MT-P0-07 confirme les 49 fichiers de l'archive.
- [ ] MT-P0-08 confirme que `main` pointe toujours sur `341929b`.
- [ ] MT-P0-09 ne révèle aucun secret ni artefact de build.
- [ ] MT-P0-10 confirme la CI verte sur les 3 OS, les sanitizers et Miri.
- [ ] Le rapport de revue `code-reviewer` est présent dans `docs/reviews/`.

## Critère de sortie de la Phase 1

La Phase 1 est validée lorsque :

- [x] MT-P1-01 passe localement (fmt, clippy, 74 tests, no-alloc, build release).
- [x] MT-P1-04 passe automatiquement (limiteur).
- [ ] MT-P1-02, MT-P1-03 et MT-P1-07 sont validés sur la machine de développement.
- [ ] MT-P1-05 atteint BPM ≥ 95 % et tonalité ≥ 80 % sur un corpus réel.
- [ ] MT-P1-06 mesure une latence < 10 ms et zéro xrun sur 10 minutes.
- [ ] MT-P1-08 valide ASIO/JACK si le matériel est disponible.
- [x] La coverage est ≥ 60 % sur `audio/` et `analysis/` : `audio/` agrégat ≈ 73,4 % (`backend` 60,57 %, `decode` 63,11 %, `engine` 93,12 %), `analysis/` > 95 % ; le job CI `Coverage` vérifie le seuil global testable.
- [x] La CI est verte sur le commit poussé (3 OS, sanitizers, Miri) : run `49640231246`, 8/8 jobs verts sur `b8b9467`.
- [x] Les rapports de revue `code-reviewer` sont présents dans `docs/reviews/` (initiale + suivi approuvé).

## Reportés — validations matérielles de la Phase 1

**Décision utilisateur du 2026-12-15** : la Phase 2 démarre sans attendre ces validations, car elles exigent le matériel, le casque et le corpus réel de l'utilisateur. La Phase 1 reste **non validée matériellement** ; ces scénarios doivent être exécutés avant toute release ou déclaration de Phase 1 terminée. Les procédures détaillées restent dans les sections `MT-P1-*` ci-dessus.

- [ ] **MT-P1-02 — Sortie audio et formats.** Prérequis : périphérique stéréo f32. Actions : démarrer la sortie, charger WAV, MP3, FLAC, AIFF, OGG et M4A, puis Play/Pause/Stop sur chaque piste. Attendu : backend, taux et périphérique affichés ; six formats décodés ; format invalide rejeté sans panic ; commandes réactives ; underruns à zéro ; Cue recharge le début.
- [ ] **MT-P1-03 — Deux decks, crossfader, EQ, filtre.** Prérequis : MT-P1-02 validé, deux pistes chargées. Actions : jouer A+B, balayer le crossfader avec Smooth/Scratch/Dip, couper Low/Mid/High, balayer le filtre -1→+1 et la résonance, activer Thru. Attendu : aucun clic aux extrémités ; kills complets et retour à 0 dB ; filtre sans saturation ; Thru additionne les decks sans crossfader.
- [ ] **MT-P1-05 — BPM et tonalité sur corpus réel.** Prérequis : 10 morceaux annotés (BPM + tonalité). Actions : analyser chaque morceau, comparer BPM (±0,5 BPM, half/double accepté), tonalité et Camelot. Attendu : BPM ≥ 9,5/10 (95 %), tonalité ≥ 8/10 (80 %), UI non bloquée. Les tests synthétiques 90/128 BPM et C/A mineur ne remplacent pas ce corpus.
- [ ] **MT-P1-06 — Latence et xruns sur 10 minutes.** Actions : lire deux pistes en boucle pendant 10 min, relever la latence aller-retour et le compteur d'xruns. Attendu : latence < 10 ms sur au moins une configuration supportée, zéro xrun sur 10 min. Le choix de buffer 64/128/256 n'est pas encore exposé en Phase 1.
- [ ] **MT-P1-07 — Waveforms à 60 FPS.** Prérequis : MT-P1-02 validé. Actions : charger deux pistes, jouer et observer le compteur FPS pendant 5 min. Attendu : moyenne ≥ 60 FPS, sans chute durable pendant les interactions.
- [ ] **MT-P1-08 — ASIO et JACK.** Prérequis : SDK Steinberg, serveur JACK et matériel compatible. Actions : compiler `--features asio`, lancer master/cue sur le matériel, répéter avec JACK si disponible. Attendu : lecture master/cue sans xrun. ASIO/JACK ne sont pas compilés par la CI par défaut.

**Déjà validés** : MT-P1-01 (fmt, clippy, 74 tests, no-alloc, build release), MT-P1-04 (limiteur automatique), couverture ≥ 60 % (`audio/` ≈ 73,4 %, `analysis/` > 95 %), CI verte 8/8 (run `49640231246` sur `b8b9467`) et rapports de revue dans `docs/reviews/`.

## Phase 2 — scénarios manuels (non validés)

**Statut : partiels.** Le time-stretch/Key Lock, le pitch ±12, le scratch (case + offset), le brake/start, la beatgrid éditable (premier temps, BPM, ancres, tap tempo), le sync tempo + phase approché, les hot cues (persistés dans un fichier de configuration), le Beat Jump, les loops (manuelle In/Out et longueur 1/32→32 temps), le Loop Roll, le Slip (Flux) et le Slicer 8 tranches sont implémentés côté code ; les critères ci-dessous ne sont pas validés matériellement. Les hot cues sont persistés dans un fichier TSV du répertoire de configuration ; la beatgrid n'est pas encore persistée en base (Phase 3 SQLite).

### MT-P2-01 — Key Lock et pitch

**Prérequis** : sortie audio active (MT-P1-02), deux morceaux chargés.

1. Jouer le deck A à 128 BPM, activer Key Lock, monter le pitch à +12 demi-tons puis redescendre à -12.
2. Couper Key Lock et refaire le geste.
3. Comparer à l'oreille et, si possible, mesurer la fréquence d'un ton pur.

**Résultat attendu** : avec Key Lock, le tempo change sans dérive tonale perceptible (cible < 5 cents sur ±20 %, non mesurée sur matériel) ; sans Key Lock, le pitch suit la vitesse ; aucun clic brutal. **Statut : non exécuté matériellement ; test FFT synthétique 440 Hz à rates 0,8 et 1,2 (< 5 cents) vert.**

### MT-P2-02 - Scratch, Slip et reprise

**Prérequis** : piste chargée, lecture active. **Note** : l'offset positif est borné à la trame la plus récente ; le scratch arrière est couvert.

1. Activer le scratch, déplacer rapidement vers l'arrière puis revenir, relâcher.
2. Vérifier l'absence de clic et la reprise de la lecture.
3. Cliquer dans la waveform pour demander un seek ; vérifier que la tête de lecture et le son reprennent à la position visée.

**Résultat attendu** : scratch fluide, pas de clic mesurable, reprise cohérente après seek (le ring source est vidé par handshake, le pré-roll STFT de 0,15 s évite le silence après reset ; le ring de sortie du worker peut encore rejouer ~85 ms d'anciens échantillons). **Statut : non exécuté matériellement ; tests automatisés de continuité, d'analyse spectrale synthétique (ratio HF < 0,01) et de seek décodeur+worker verts.**

### MT-P2-03 — Sync tempo + phase et master

**Prérequis** : deux morceaux analysés avec BPM différents, chargés.

1. Activer « Sync tempo + phase » sur le follower, vérifier que le pitch fader du follower est piloté.
2. Choisir le master dans le sélecteur « Master auto / Master A / Master B » et vérifier que le follower suit le bon deck (le couple est géré par `EngineCommand::SetSync`/`EngineHandle::sync_pair` et affiché dans la barre de mixage sous la forme « Sync : Deck X maître → Deck Y suiveur »).
3. Changer le pitch du master et vérifier que le follower suit.
4. Vérifier dans chaque panneau de deck l'affichage de la latence interne du stretch (« Latence stretch … ms », latences d'entrée/sortie Signalsmith) ; noter que la latence du périphérique n'y est pas incluse.
5. Laisser jouer 60 s et relever l'écart de beat.

**Résultat attendu** : beats alignés, dérive < 1 ms sur 60 s après verrouillage. **Statut : non exécuté matériellement ; la simulation PI sur 60 s (128 vs 124,2 BPM) vérifie une dérive < 1 ms. Le BPM des pistes et le mode maître sont portés côté moteur (`SetTrackInfo`/`SetSync`, test unitaire vert), et l'UI affiche l'état du couple maître → suiveur ainsi que les latences internes Signalsmith (test de visibilité des atomiques vert). Depuis la revue, la phase utilise une position audible compensée (ring de sortie + `input_latency`/`output_latency` Signalsmith), le correcteur PI n'est intégré que si les deux platines jouent réellement, et une garde empêche toute correction hors lecture ; la latence du périphérique réel n'est pas mesurée, donc le critère matériel reste à confirmer.**

### MT-P2-04 - Brake/start configurable

**Prérequis** : piste chargée et lecture active. **Note** : les durées sont réglables par deck via les sliders « Brake (ms) » et « Start (ms) » (50 à 2 000 ms).

1. Régler le brake à 250 ms puis à 1 000 ms, cliquer sur Stop pendant la lecture.
2. Vérifier que la vitesse décroît progressivement jusqu'à l'arrêt, sans clic ni coupure brutale.
3. Recharger la piste et régler le start à 50 ms puis à 1 000 ms, lancer la lecture.
4. Vérifier la montée en vitesse progressive et comparable pour les deux réglages.

**Résultat attendu** : freinage et démarrage progressifs sur la durée configurée, sans clic ; le deck s'arrête et le consumer est retiré après le freinage. **Statut : non exécuté ; rampe testée unitairement (tests `rate_ramp_starts_and_brakes_in_configured_time` et `brake_stops_after_configured_frames`).**

### MT-P2-05 — Beatgrid éditable et premier temps

**Prérequis** : deux morceaux chargés et analysés (BPM et premier temps détectés). **Note** : la beatgrid est éditable par deck (premier temps, BPM, ancres, tap tempo) et la phase de sync utilise cette grille.

1. Vérifier le premier temps et le BPM affichés dans chaque deck, puis régler le premier temps sur le premier kick audible et le BPM sur la valeur réelle.
2. Ajouter une ancre au temps courant sur un passage dont le tempo change, retirer l'ancre, vérifier la continuité de la grille.
3. Taper 8 temps sur « Tap » et vérifier que le BPM converge vers 120 BPM.
4. Activer le sync phase et vérifier que l'alignement visuel des phases reste stable pendant 30 s.

**Résultat attendu** : grille alignée sur le morceau, édition sans saut de phase, tap tempo à ±1 BPM, sync phase stable visuellement. **Statut : non exécuté matériellement ; tests unitaires beatgrid/premier temps verts (phase, ancres, décalage, tap tempo).**

### MT-P2-06 - Hot cues et Beat Jump

**Prérequis** : piste chargée et analysée (BPM et durée disponibles).

1. Pendant la lecture, cliquer sur un pad vide pour poser un hot cue ; cliquer à nouveau dessus pour revenir à sa position. Vérifier que le seek vise la position enregistrée.
2. Renommer le cue dans le sélecteur « Nom du cue », puis faire un clic droit sur le pad pour l'effacer.
3. Choisir un pas de Beat Jump (1/2/4/8/16 temps) et cliquer sur « − » ou « + » ; vérifier que la position saute du nombre de temps choisi et reste bornée au début et à la fin de la piste.
4. Poser et renommer des cues, fermer puis relancer l'application (ou recharger la même piste dans un autre deck) : vérifier que les cues et leurs noms sont restaurés, que ceux d'une autre piste ne sont pas affectés et que l'effacement est bien persisté.

**Résultat attendu** : 8 hot cues colorés par deck, nommables, effaçables et persistés par piste entre deux lancements ; seek de hot cue et Beat Jump fiables via le handshake décodeur/worker (le ring de sortie peut rejouer ~85 ms d'anciens échantillons). **Statut : non exécuté matériellement ; tests unitaires `HotCueBank`, `beat_jump_target` et persistance TSV, plus test d'intégration `hot_cues_survive_a_reload` verts ; redémarrage réel multi-session à vérifier (MT-P2-06).**

### MT-P2-07 - Loops manuel et longueur 1/32→32 temps

**Prérequis** : piste chargée et analysée (BPM et durée disponibles).

1. Pendant la lecture, cliquer sur « In » puis sur « Out » pour définir une boucle manuelle ; vérifier que la lecture revient au point In à chaque fin de boucle et que « Loop off » rend la lecture normale.
2. Choisir une longueur de 1/32, 1/4, 1, 4 puis 32 temps, cliquer sur « Auto » et vérifier que la boucle couvre la longueur choisie à partir de la position courante.
3. Vérifier visuellement et à l'oreille la transition au point de boucle (le wrap passe par un seek décodeur/worker et réinitialise le time-stretch, un léger raccord est possible).

**Résultat attendu** : boucle active maintenue sur la plage In/Out ou sur la longueur choisie, sortie propre avec « Loop off », position de boucle visible. **Statut : non exécuté matériellement ; tests unitaires `loop_range` et test d'intégration WAV 440/880 `loop_wraps_work_to_loop_start` verts. Le wrap est vérifié par blocs (surplus possible ≤ 512 trames source) et le ring de sortie peut rejouer ~85 ms d'anciens échantillons au raccord.**

### MT-P2-08 - Loop Roll, Slip et Slicer

**Prérequis** : piste chargée et analysée (BPM et durée disponibles).

1. Choisir une longueur de Loop Roll (1/8, 1/4, 1/2, 1 ou 2 temps), presser « Roll » et maintenir ; vérifier que la boucle temporaire se répète, puis presser « Relâcher » et vérifier que la lecture reprend à la position virtuelle correspondant au temps écoulé.
2. Activer « Slip (Flux) », effectuer un scratch avec la case Scratch/le slider d'offset puis revenir ; vérifier que le relâchement reprend à la position virtuelle (horloge Slip basée sur le temps réel × taux courant). Désactiver Slip et vérifier le retour à la position virtuelle.
3. Définir une boucle active, puis maintenir l'un des 8 boutons Slicer ; vérifier que la tranche correspondante boucle pendant l'appui et qu'au relâchement la boucle précédente est restaurée (ou aucune boucle s'il n'y en avait pas).

**Résultat attendu** : Loop Roll et Slip reviennent à la position virtuelle sans boucle résiduelle, Slicer découpe la région en 8 tranches momentanées et restaure la boucle précédente. Le wrap et les seeks passent par le handshake décodeur/worker (le stretch et l'historique sont réinitialisés, le ring de sortie peut rejouer ~85 ms d'anciens échantillons et un léger raccord est possible). **Statut : non exécuté matériellement ; tests unitaires `SlipClock`, `LoopRoll`, `slice_range` et tests d'intégration `loop_roll_release_resumes_at_virtual_target` et `slip_scratch_release_seeks_virtual_target` verts.**

## Phase 3 — scénarios manuels (non validés)

**Statut : validations automatisées/mockées vertes ; scénarios réels ci-dessous non exécutés** (matériel/corpus/réseau/identifiants requis). L'UI minimale de bibliothèque et la persistance SQLite des hot cues/beatgrid sont branchées ; aucun résultat réel n'est coché.

### MT-P3-01 — Socle SQLite versionné, migrations et hot cues/beatgrid

**Prérequis** : build avec la feature `library` (activée par `ui`/`app`), racine de configuration accessible en écriture.

1. Ouvrir une base neuve via `Library::open` (répertoire de configuration OS, `seamless/seamless.db`) et vérifier `PRAGMA user_version` = 2 et la présence des tables `tracks`, `tags`, `crates`, `playlist_tracks`, `hot_cues`, `beatgrids`, `beatgrid_anchors`, `history`, `settings`, `covers`, `cache_entries`, `oauth_tokens`.
2. Rouvrir la base et vérifier que la migration est idempotente ; forcer une version supérieure et vérifier le refus `SchemaTooRecent`.
3. Enregistrer des hot cues avec un nom contenant des accents puis les recharger depuis une nouvelle connexion ; effacer/renommer un cue et vérifier la persistance.
4. Lancer l'application avec un ancien `seamless/hot_cues.tsv` contenant des cues : vérifier l'import unique vers SQLite, le marqueur `legacy_hot_cues_imported`, puis modifier un cue et redémarrer pour confirmer que le TSV ne réécrase plus la base. Modifier la beatgrid d'un deck, cliquer l'enregistrement et recharger la même piste après redémarrage.
5. Couper/renommer le fichier SQLite et vérifier le repli TSV des hot cues et l'affichage de l'erreur de bibliothèque.

**Résultat attendu** : version de schéma à 2, tables créées, aucune erreur à la réouverture, hot cues/beatgrid restitués à l'identique et isolés par piste, migration TSV unique. **Statut : non exécuté manuellement ; tests unitaires `migration_creates_tables_and_is_idempotent`, `recent_schema_is_rejected`, `hot_cues_roundtrip_and_isolate_tracks`, `imports_legacy_hot_cues_once`, `beatgrid_roundtrip`, et tests d'intégration `sqlite_library_persists_hot_cues_between_connections`, `library_import_search_playlists_and_beatgrid_on_disk` (`tests/library.rs`) verts en mémoire et sur fichier temporaire.**

### MT-P3-02 — Import réel, ID3, doublons et pochettes

**Prérequis** : dossier de musique réel (WAV/MP3/FLAC/OGG/M4A, fichiers avec/sans tags ID3v2.3/v2.4 et pochettes), accès réseau pour MusicBrainz/Cover Art Archive si pochettes en ligne testées.

1. Importer un dossier via le champ « Dossier » puis « Importer » de l'UI ; vérifier le rapport scannés/ajoutés/doublons/erreurs et la liste des pistes.
2. Importer à nouveau le même dossier : vérifier que tous les fichiers sont comptés comme doublons (empreinte SHA-256 ou artiste/titre) et qu'aucune piste n'est dupliquée.
3. Vérifier titre/artiste/album/durée des MP3 ID3v2.3 et v2.4, ainsi que la pochette stockée en base (`covers`) ; couper le réseau et vérifier que l'import reste fonctionnel avec un avertissement de pochette non bloquant.
4. Importer un corpus d'environ 10 000 fichiers et mesurer la durée totale (< 2 min attendu) et la taille de `seamless.db` (< 500 Mo attendu).

**Résultat attendu** : import correct, doublons ignorés, métadonnées/pochettes restituées, pannes réseau non bloquantes ; critères 10 000 fichiers < 2 min et DB < 500 Mo mesurés. **Statut : non exécuté sur corpus réel ; tests unitaires d'import/ID3/doublons/pochettes simulées et test d'intégration sur fichiers factices verts.**

### MT-P3-03 — Recherche, tri, crates et smart playlists

**Prérequis** : bibliothèque contenant plusieurs pistes avec BPM, tonalité et énergie variés.

1. Rechercher par fragments de titre/artiste/album, y compris avec accents et requête multi-mots ; vérifier la recherche floue (sous-chaîne/sous-séquence).
2. Trier par titre, artiste, BPM, tonalité, énergie, durée et date d'ajout, en ordre croissant puis décroissant ; vérifier la stabilité du tri multi-colonnes.
3. Créer une crate, y ajouter/retirer des pistes, redémarrer et vérifier la persistance.
4. Créer une smart playlist (ex. `bpm BETWEEN 120 AND 126 AND key == "8A"` ou `energy >= 7`) ; vérifier les pistes retournées et qu'une règle invalide est refusée proprement.

**Résultat attendu** : recherche/tri conformes, crates et smart playlists persistées, règles correctement évaluées. **Statut : non exécuté manuellement ; tests unitaires de recherche floue/tri/règles/crates/playlists et test d'intégration sur fichier temporaire verts. UI minimale : création de crate/smart et liste ; édition complète des membres/playlists à faire.**

### MT-P3-04 — Aide à la sélection, historique et automix

**Prérequis** : au moins 5 morceaux analysés avec BPM et tonalités Camelot compatibles/variées, sortie audio fonctionnelle.

1. Depuis une piste de référence, vérifier les suggestions : BPM ±3 %, tonalités Camelot compatibles prioritaires, score décroissant.
2. Vérifier l'historique après lecture de plusieurs pistes (ordre anté-chronologique, limite demandée).
3. Générer un plan automix de 5 morceaux en modes fade, cut et tempo match ; vérifier les transitions calculées.
4. Écouter l'enchaînement réel de 5 morceaux (une fois la lecture automix branchée) et vérifier l'absence de silence/clic et la synchronisation des transitions.

**Résultat attendu** : suggestions et plan conformes, historique persisté, écoute automix sans silence/clic. **Statut : non exécuté ; tests unitaires d'aide à la sélection/historique/plan automix verts. La lecture automix réelle n'est pas branchée dans l'UI (bouton « Automix 5 » affiche seulement le nombre de transitions).**

### MT-P3-05 — YouTube Music : OAuth, cache, recherche et yt-dlp

**Prérequis** : identifiants OAuth Google de test, navigateur, réseau, binaire `yt-dlp` installé dans le `PATH`, compte YouTube Music de test.

1. Lancer le flux OAuth PKCE (URL d'autorisation, consentement, code, échange, refresh) et vérifier le stockage chiffré du token en base ; rouvrir la base et relire le token avec la même clé.
2. Vérifier qu'une mauvaise clé ou un chiffré altéré renvoie `LibraryError::Crypto` sans paniquer.
3. Effectuer une recherche et lister des playlists via l'API YouTube Data réelle ; vérifier le cache AES-256-GCM.
4. Résoudre un flux audio via `yt-dlp` en sous-processus sans shell et vérifier l'absence de contournement DRM ; couper le réseau et vérifier les erreurs propres.
5. Vérifier que l'avertissement CGU YouTube Music est affiché dans le panneau Bibliothèque.

**Résultat attendu** : OAuth/cache/recherche/lecture réels fonctionnels et avertissement visible. **Statut : non exécuté (identifiants/réseau/yt-dlp requis) ; tests unitaires OAuth PKCE/URL/échange/refresh, chiffrement tokens/cache, API YouTube et runner yt-dlp mockés verts ; avertissement CGU compilé dans l'UI.**

## Phase 4 — effets (4.1 implémenté, validations réelles non exécutées)

**Statut : validations automatisées vertes ; scénarios réels ci-dessous non exécutés** (matériel audio et mesure CPU requis). Les 15 effets internes, le chaînage 3 slots/deck + 3 master, le sampler 4.2, le pipeline Stems 4.3 et la vue Pro 4 platines 4.4 sont branchés ; VST3/AU et le séparateur Demucs ONNX restent différés (ADR-014/015).

### MT-P4-01 — Effets deck et master : écoute, dry/wet, limiteur et CPU

**Prérequis** : deux morceaux chargés sur A/B, sortie audio fonctionnelle, moyen de mesurer la charge CPU du processus audio, sortie master enregistrable ou écoutable au casque.

1. Sur chaque deck, activer les 3 slots avec des types différents parmi les 15 effets et régler Qté/Mix de 0 à 100 %. Écouter chaque type sur chaque deck puis sur le master : Bypass et Mix à 0 restituent le signal sec ; un effet actif avec Qté/Mix > 0 produit un changement audible, non silencieux et non saturé.
2. Vérifier les 15 types : Filter (passe-bas/passe-haut), Noise (bruit filtré), Jet/Space/Flanger/Phaser (modulations), Echo/Delay/Reverb (retards/queue), Bitcrusher/Gate, Roll/Spiral/Trans synchronisés au BPM du deck (120 BPM par défaut sans analyse).
3. Pendant la lecture, alterner Bypass ↔ effet actif et déplacer rapidement Qté/Mix : aucun clic, drop, xrun ni saturation. Même avec 3 effets master à 100 % wet et volume master élevé, aucun dépassement au-delà du plafond brickwall (-0,3 dBFS) : le limiteur reste le dernier étage.
4. Mesurer l'utilisation CPU du thread audio avec 3 effets actifs par deck + 3 effets master actifs à 48 kHz et buffer réel : objectif < 5 % du CPU de la machine de référence. Le test automatisé `cargo test --locked --all-targets --features audio,ui` couvre l'absence d'allocation (`engine_render_with_active_effects_does_not_allocate`).
5. Changer de périphérique ou couper/rétablir la sortie pendant les effets : pas de panic, compteurs d'erreurs/xruns cohérents, replay propre après reprise.
6. VST3/AU sandboxé : non implémenté ; scénario à rédiger avec l'ADR/licence lors de l'ajout.

**Résultat attendu** : les 15 effets et le chaînage réagissent de façon audible et contrôlée, sans clic/saturation/drop, limiteur toujours dernier, CPU audio < 5 %. **Statut : non exécuté manuellement ; tests unitaires DSP, tests moteur et test `no_alloc` verts en local (voir `docs/reviews/2026-12-19-phase-4-effets.md`).**

### MT-P4-02 — Sampler 16 pads × 8 banques, sync BPM et Loop Recorder

**Prérequis** : sortie audio active, morceau à 120 BPM sur le deck A, samples chargés via l'API moteur.

1. Choisir une banque, un mode One-shot/Loop/Gate, le routage Master/Cue et la synchro BPM ; déclencher les 16 pads à différents moments : le One-shot s'arrête seul, le Loop boucle, le Gate s'arrête au relâchement (clic droit), le curseur Cue n'est audible que routé Cue.
2. Régler le tempo du deck A et vérifier que le pad synchronisé suit le BPM maître et démarre aligné sur la phase de beat.
3. Lancer « Capturer 2 s » (Loop Recorder Deck A → pad), laisser la capture se terminer, puis déclencher le pad : le loop capturé est audible sans clic.
4. Tests automatisés : sampler, moteur (capture Deck/Master, routage, phase) et `no_alloc` avec sampler actif.

**Statut : non exécuté manuellement ; tests unitaires et moteur verts en local.**

### MT-P4-03 — Stems : pipeline OLA, mixage EQ/filtre et Stems EQ

**Prérequis** : stems 4 bus générés par le séparateur disponible ; sortie audio ou analyse hors ligne.

1. Séparer 30 s de musique avec Demucs v4 htdemucs ONNX Runtime (GPU si disponible, sinon CPU) : mesurer SNR > 40 dB par rapport à la référence et vérifier un débit ≥ 1× temps réel.
2. Régler gain, EQ 3 bandes et filtre par stem (Vocals, Drums, Bass, Other), activer/désactiver Stems EQ : vérifier l'effet audible et l'absence de clic.
3. Tests automatisés : reconstruction OLA synthétique > 40 dB, 4 bus non silencieux, mixeur EQ/gain/bypass.

**Statut : pipeline et mixeur testés localement ; Demucs ONNX et mesures réelles non exécutés (ADR-014).**

### MT-P4-04 — Vue Pro quatre platines, EQ/filtres et stabilité

**Prérequis** : 4 morceaux chargés sur A/B/C/D, sortie multi-canaux ou master + cue.

1. Passer en vue « Pro 4 », charger A/B/C/D, régler volumes, EQ, filtres et effets par deck : C/D restent audibles indépendamment du crossfader A/B, le cue suit la platine sélectionnée.
2. Vérifier que le limiteur brickwall reste le dernier étage sur le master avec volume et effets élevés.
3. Laisser tourner 4 platines en charge 30 min : aucun xrun, clic, désynchronisation ou dérive mémoire.
4. Tests automatisés : moteur 4 decks, cue C, filtre/effet C, limiteur, `no_alloc`.

**Statut : tests automatisés verts ; validation matérielle 30 min non exécutée.**

## Phase 5 — Matériel : MIDI/HID, Lua sandboxé, DVS (validations réelles non exécutées)

**Statut : code, backend virtuel et tests automatisés verts en local ; scénarios matériels ci-dessous non exécutés.**

### MT-P5-01 — Contrôleur MIDI/HID virtuel puis DDJ-400 réel, Learn, LED et écrans

**Prérequis** : sortie audio active, DDJ-400 (ou contrôleur compatible) branché, `midir`/`hidapi` intégrés via ADR-017, écrans et LEDs fonctionnels.

1. Dans le panneau Contrôleurs, vérifier le backend virtuel DDJ-400 : simuler Note 11 (lecture deck A), CC 7 (pitch), CC 20 (effet) et Note 36 (sampler) ; les actions doivent suivre le mapping JSON et être journalisées sans allocation dans le callback audio.
2. MIDI Learn : armer « Lecture Deck A » ou un effet, envoyer un Note/CC physique, vérifier l'écriture du JSON puis recharger l'application et confirmer que le contrôle fonctionne toujours.
3. Modifier le fichier de mapping hors application et vérifier le hot-reload ; tester LED feedback (Note On/Off) et les écrans Pioneer/Denon/Numark sur matériel réel.
4. Simuler/injecter des rapports HID et vérifier la détection d'événements ; sur matériel, vérifier l'énumération des ports et l'absence de messages perdus.
5. Tests automatisés : `tests/controller_phase5.rs` (DDJ-400 virtuel, Learn persistant, hot-reload, LEDs, écrans 3 marques, HID virtuel).

**Statut : non exécuté sur matériel réel ; tests d'intégration virtuels verts en local (ADR-017).**

### MT-P5-02 — Scripts Lua 5.4 sandboxés et quota d'instructions

**Prérequis** : feature `controllers`/`app`, script dans le panneau Contrôleurs.

1. Exécuter un script `on_event` qui mappe des événements contrôleur virtuels vers `deck.play`, `deck.setPitch`, `fx.setParam`, `sampler.trigger` ; vérifier les actions produites hors callback audio.
2. Vérifier que `os`, `io`, `package`, `debug`, `dofile`, `loadfile`, `load` et `require` sont indisponibles ; lancer une boucle infinie et vérifier l'arrêt par quota d'instructions sans figer l'UI.
3. Tests automatisés : `controller::lua` (globals retirés, boucle infinie stoppée, mapping événements, bornage) et `tests/controller_phase5.rs`.

**Statut : non exécuté avec des scripts utilisateur réels ; tests automatisés verts en local (ADR-016).**

### MT-P5-03 — DVS : timecode synthétique et validation réelle Serato/Traktor/VirtualDJ

**Prérequis** : platine vinyle/CDJ ou source timecode réelle, carte phono/sortie casque, protocoles réels disponibles.

1. Dans le panneau Contrôleurs, générer 1 s de timecode synthétique pour Serato, Traktor et VirtualDJ (vitesses 0,5/1,0/1,5) et vérifier position, pitch, vitesse et confiance ; le décodeur ne doit pas allouer.
2. Sur matériel réel, brancher l'entrée phono et vérifier le décodage des timecodes Serato/Traktor/VirtualDJ, la précision < 2 ms, le scratch, la face A/B et l'absence de saut de position.
3. Couper le signal et vérifier que la position reste stable sans saut ; ajouter du bruit et vérifier la confiance.
4. Tests automatisés : `dvs` (3 formats ±1 ms, streaming, bruit, silence/NaN) et `tests/no_alloc.rs` (test DVS).

**Statut : synthétique et `no_alloc` verts ; protocoles réels, carte phono et entrée matérielle non implémentés/validés.**

## Phase 6 — enregistrement, diffusion, vidéo, karaoké (implémenté localement, validations réelles non exécutées)

**Statut : tests automatisés verts en local ; scénarios réels ci-dessous non exécutés (serveur Icecast/Shoutcast, OBS, GPU/décodage vidéo, écoute karaoké requis).** Les prises master, encodeurs WAV/MP3/FLAC, `.cue`, client HTTP de diffusion, pipeline vidéo CPU de référence, parseur CD+G et panneau UI Phase 6 sont branchés ; décodage réel des conteneurs vidéo et backends GPU restent différés (ADR-018/019).

### MT-P6-01 — Enregistrement master WAV 24-bit / MP3 320 / FLAC, `.cue` et absence de drop

**Prérequis** : deux morceaux chargés A/B, sortie audio fonctionnelle, espace disque suffisant, outil d'écoute/DAW capable d'ouvrir WAV 24-bit/FLAC/MP3.

1. Ouvrir le panneau « Phase 6 — Enregistrement, Diffusion, Vidéo, Karaoké », choisir WAV 24-bit, un chemin relatif ou utilisateur et un titre, puis « Démarrer l'enregistrement master ».
2. Jouer du son sur A/B et déplacer le crossfader pendant au moins 30 s ; cliquer « Marquer » avec un titre de piste à quelques reprises, puis « Arrêter et écrire le `.cue` ».
3. Vérifier que le WAV fait 24 bits/48 kHz stéréo, que le nombre de trames correspond à la durée sans trou/drop, que le `.cue` référence le bon fichier et contient `TRACK 01/02…` et les `INDEX 01` aux positions des marques.
4. Répéter avec MP3 320 et FLAC ; décoder les trois fichiers dans un lecteur/DAW et vérifier la durée, le niveau, l'absence de coupure au démarrage/arrêt et la cohérence du `.cue`.
5. Laisser une session longue (plusieurs minutes) en FLAC et surveiller la mémoire : `flacenc` accumule les échantillons jusqu'à l'arrêt (limite documentée ADR-018).

**Résultat attendu** : trois formats lisibles, aucun drop, `.cue` valide, niveau master limité. **Statut : non exécuté manuellement ; tests d'intégration locaux verts (WAV 24-bit + `.cue`, FLAC et MP3 décodés par Symphonia, rejet d'index de prise invalide) et `no_alloc` avec prise master. Session longue/mémoire FLAC non mesurées.**

### MT-P6-02 — Diffusion Icecast/Shoutcast réelle et capture OBS

**Prérequis** : serveur Icecast ou Shoutcast accessible (hôte/port/montage/mot de passe source), client d'écoute (VLC ou navigateur), OBS Studio installé.

1. Démarrer Icecast (ou Shoutcast), configurer dans le panneau Phase 6 le protocole, l'hôte, le port, le montage, le mot de passe et le nom ; cliquer « Démarrer la diffusion MP3 320 ».
2. Ouvrir l'URL du montage dans VLC/navigateur : le flux doit être audible, non silencieux, sans clic ni coupure, avec le bon débit et le nom de station si le serveur l'affiche.
3. Tester un mauvais mot de passe : la diffusion doit être refusée avec une erreur HTTP 401 visible, sans paniquer l'application.
4. Dans OBS, ajouter une « Source navigateur » ou « Source média » pointant vers l'URL du flux (ou capturer la sortie master) ; vérifier l'audio dans le mixeur OBS, enregistrer/streamer 1 min et contrôler l'image et le son.
5. Arrêter la diffusion puis la redémarrer ; vérifier que le serveur ferme proprement et que les compteurs de dépassements restent nuls en fonctionnement nominal.

**Résultat attendu** : flux Icecast/Shoutcast audible, auth et métadonnées correctes, capture OBS fonctionnelle. **Statut : non exécuté (serveur et OBS requis) ; test d'intégration local vert avec serveur Icecast mocké (flux MP3 décodé et rejet HTTP 401), capture OBS documentée ici seulement.**

### MT-P6-03 — Conteneurs MP4/MKV/AVI/MOV, décodage vidéo réel et backends GPU

**Prérequis** : fichiers MP4, MKV, AVI et MOV réels (H.264/HEVC etc.), GPU et pilotes OpenGL/Vulkan/DirectX disponibles, écran supplémentaire pour le plein écran dédié.

1. Dans le panneau Phase 6, saisir le chemin de chaque fichier et cliquer « Sonder » : vérifier la détection du conteneur et les erreurs propres pour un fichier inconnu/absent.
2. Tenter la lecture réelle des quatre conteneurs et vérifier le décodage vidéo effectif : **non implémenté dans cette build** (seul le sondage existe, ADR-019) ; noter le résultat pour la suite.
3. Lorsque le backend GPU sera branché, basculer successivement OpenGL, Vulkan et DirectX et vérifier l'absence de corruption, la fluidité et le plein écran sur l'écran dédié.
4. Mesurer la synchronisation vidéo/audio avec un clap ou un compteur de trames : objectif ±1 frame.

**Résultat attendu** : conteneurs identifiés, décodage/GPU réels fonctionnels, sync ±1 frame. **Statut : non exécuté ; sondage et pipeline CPU synthétique testés localement. Décodage MP4/MKV/AVI/MOV réel, backends GPU réels et plein écran dédié restent à faire.**

### MT-P6-04 — Transitions synchronisées au crossfader, LUT, flou, glitch et visualiseur FFT

**Prérequis** : deux sources vidéo avec repères visuels (une fois le décodage réel disponible), fichier LUT `.cube`, audio actif.

1. Régler la transition sur Coupe/Fondu/Balayage/Glitch et déplacer le crossfader A/B : l'image doit suivre la position du crossfader sans décalage perceptible ; vérifier aussi l'aperçu CPU synthétique du panneau.
2. Charger une LUT `.cube` puis la retirer : les couleurs doivent changer de façon cohérente et revenir à l'état initial ; tester un fichier LUT invalide et vérifier le message d'erreur.
3. Régler flou (0 à 8) et glitch (0 à 1) : l'effet doit être visible, borné et sans plantage ; activer/désactiver le visualiseur FFT et vérifier que les barres réagissent au spectre audio.
4. Cliquer « Plein écran » puis quitter : la fenêtre bascule correctement ; vérifier ensuite une sortie dédiée sur second écran lorsque disponible.

**Résultat attendu** : transition synchronisée, shaders LUT/flou/glitch visibles et visualiseur FFT réactif. **Statut : non exécuté visuellement ; tests unitaires LUT/flou/glitch/FFT/transition et test d'intégration pipeline verts localement. Rendu GPU réel et synchronisation ±1 frame à confirmer.**

### MT-P6-05 — Karaoké MP3+G / CDG réel lisible

**Prérequis** : couple réel `chanson.mp3` + `chanson.cdg` (même radical), sortie audio active, accents/paroles connus.

1. Dans le panneau Phase 6, charger le chemin du MP3 ou du CDG : vérifier le nombre de paquets et la détection de la paire ; tester un couple manquant et vérifier l'erreur.
2. Cliquer « Lancer sur la platine A » : la musique doit démarrer sur A et l'image karaoké 300×216 doit afficher les paroles aux bons moments, avec couleurs, bordure, défilement et transparence corrects.
3. Vérifier la synchronisation paroles/chant sur plusieurs minutes, puis « Arrêter la platine A » et relancer ; vérifier qu'aucun paquet n'est perdu et que l'affichage reste lisible.
4. Tester un CDG bidon (taille non multiple de 24) : erreur explicite sans panique.

**Résultat attendu** : paroles lisibles et synchronisées avec l'audio. **Statut : non exécuté avec un vrai MP3+G ; tests unitaires CDG (tuile/timeline/taille) et test d'intégration rendu verts localement. Lecture audio/visuelle réelle à valider.**

## À compléter aux phases suivantes

Ces scénarios ne sont **pas** validés à ce jour ; ils seront rédigés avec leurs prérequis, commandes et résultats attendus au moment de la phase correspondante.

| Phase | Scénarios à ajouter |
| --- | --- |
| Phase 1 — Cœur audio, UI, analyse | Scénarios MT-P1-01 à MT-P1-08 ci-dessus |
| Phase 2 - Précision et performance | MT-P2-01 à MT-P2-08 ci-dessus |
| Phase 3 — Bibliothèque et streaming | Scénarios MT-P3-01 à MT-P3-05 ci-dessus |
| Phase 4 — Effets, sampler, stems | MT-P4-01 à MT-P4-04 ci-dessus ; validations réelles (CPU, écoute, SNR Demucs, stabilité 30 min) à exécuter sur matériel |
| Phase 5 — Matériel | MT-P5-01 à MT-P5-03 ci-dessus ; validations réelles (DDJ-400/LEDs/écrans, carte phono, timecodes propriétaires, latence < 2 ms) à exécuter sur matériel |
| Phase 6 — Enregistrement, vidéo, broadcast | MT-P6-01 à MT-P6-05 ci-dessus ; validations réelles (Icecast/Shoutcast + OBS, décodage GPU MP4/MKV/AVI/MOV, sync ±1 frame, karaoké MP3+G) à exécuter sur matériel |
