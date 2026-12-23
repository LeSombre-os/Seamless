# Tests manuels ÔÇö Seamless V2

## P├®rim├¿tre

Ce document couvre les **phases 0 et 1** : fondations du projet Rust, cha├«ne d'outils, archive de la v1.2.1, hygi├¿ne Git, CI, puis moteur audio, UI et analyse. Les sc├®narios des phases 2 ├á 6 seront ajout├®s au moment de leur impl├®mentation (voir la derni├¿re section).

Tous les sc├®narios se d├®roulent ├á la racine du d├®p├┤t, sur la branche `V2`, dans PowerShell sous Windows 10/11 x64. Les commandes `cargo` sont identiques sous Linux et macOS.

## Pr├®requis g├®n├®raux

- Git install├® et d├®p├┤t clon├®.
- **Rust stable** : installer via `rustup` (rustup-init) avec la toolchain h├┤te MSVC (`stable-x86_64-pc-windows-msvc`).
- **Build Tools for Visual Studio 2022** : installer la charge de travail ┬½ D├®veloppement Desktop en C++ ┬╗ et le Windows SDK (n├®cessaires ├á l'├®dition de liens MSVC).
- Composants `rustfmt` et `clippy` install├®s (`rustup component add rustfmt clippy`).
- Aucun `cargo build` ni `cargo test` en cours pendant les v├®rifications Git.
- Pour le sc├®nario CI : acc├¿s au d├®p├┤t GitHub et workflow `.github/workflows/ci.yml` pr├®sent.

## MT-P0-01 ÔÇö Cha├«ne d'outils Windows

**Pr├®requis** : Rust et Build Tools install├®s.

```powershell
rustup --version
rustc --version
cargo --version
rustup show
rustup component list --installed
```

**R├®sultat attendu** :

- `rustc` et `cargo` r├®pondent avec une version stable.
- `rustup show` indique une toolchain active `stable-x86_64-pc-windows-msvc`.
- `rustfmt` et `clippy` figurent dans les composants install├®s.
- L'├®dition de liens MSVC est valid├®e par la compilation en MT-P0-05.

## MT-P0-02 ÔÇö Formatage

**Pr├®requis** : MT-P0-01 valid├®.

```powershell
cargo fmt --all -- --check
```

**R├®sultat attendu** : code de sortie `0`, aucune diff├®rence affich├®e. Un fichier mal format├® fait ├®chouer la commande et doit ├¬tre corrig├® avec `cargo fmt --all`.

## MT-P0-03 ÔÇö Clippy sans avertissement

**Pr├®requis** : MT-P0-01 valid├®.

```powershell
cargo clippy --all-targets -- -D warnings
```

**R├®sultat attendu** : compilation termin├®e, code de sortie `0`, aucun avertissement. Toute remarque Clippy est trait├®e comme une erreur (`-D warnings`).

## MT-P0-04 ÔÇö Tests

**Pr├®requis** : MT-P0-01 valid├®.

```powershell
cargo test --all-targets
```

**R├®sultat attendu** :

- `74 passed; 0 failed` avec les features par d├®faut (67 tests unitaires, 4 tests de d├®codage, 2 tests sans allocation, 1 smoke) ; 41 avec `--no-default-features`.
- Code de sortie `0`.
- Aucun test ignor├®.

## MT-P0-05 ÔÇö Build release

**Pr├®requis** : MT-P0-04 valid├®.

```powershell
cargo build --release
```

**R├®sultat attendu** : compilation compl├¿te, code de sortie `0`, binaire pr├®sent dans `target/release/seamless.exe` (ou `target/release/seamless` sous Linux/macOS). L'├®dition de liens MSVC valide au passage l'installation des Build Tools.

## MT-P0-06 ÔÇö Ex├®cution du binaire

**Pr├®requis** : MT-P0-05 valid├®.

```powershell
cargo run
```

**R├®sultat attendu** : la fen├¬tre egui ┬½ Seamless V2 ┬╗ s'ouvre avec l'interface de la Phase 1 ; la fermer termine le programme avec le code 0.

## MT-P0-07 ÔÇö Archive `legacy/v1.2.1/` pr├®sente et compl├¿te

**Pr├®requis** : branche `V2` avec l'archive ajout├®e ├á l'index ou commit├®e.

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

**R├®sultat attendu** :

- Les 12 entr├®es affichent `True`.
- Le dossier contient **49 fichiers**.
- `git ls-files` retourne **49** fichiers suivis (apr├¿s `git add` de l'archive).
- `git diff 341929b -M --summary` d├®tecte **47 renommages ├á 100 %**. Les 2 autres fichiers de l'archive (`AGENTS.md` et `README.md`) sont d├®tect├®s comme de nouveaux fichiers car leurs chemins racine ont ├®t├® remplac├®s par les versions V2 ; leur contenu dans `legacy/v1.2.1/` est identique ├á celui de `341929b`.

## MT-P0-08 ÔÇö `main` n'a pas boug├®

**Pr├®requis** : remote `origin` accessible.

```powershell
git fetch origin
git rev-parse main
git rev-parse origin/main
git log -1 --format='%h %s' main
```

**R├®sultat attendu** :

- `git rev-parse main` et `git rev-parse origin/main` retournent tous deux `341929b62850c06c00ba14b35fd810848a1fd7ec`.
- Le dernier commit de `main` est `341929b v1.2.1`.
- Aucun commit local sur `main` : la branche n'a pas ├®t├® modifi├®e depuis `341929b`.

Si l'une de ces valeurs diff├¿re, **arr├¬ter** : la strat├®gie de d├®p├┤t (`docs/ADR-001-strategie-depot.md`) est viol├®e et doit ├¬tre examin├®e avant de continuer.

## MT-P0-09 ÔÇö Aucun secret ni binaire de build dans le diff

**Pr├®requis** : modifications de la Phase 0 index├®es (`git add`), pas encore pouss├®es.

```powershell
git status --short
git diff --cached --name-only
git diff --cached --stat
git check-ignore -v target
git ls-files | Select-String -Pattern '(^|/)(target|data|downloads)/|\.env$|\.pdb$|\.dSYM$'
git diff --cached | Select-String -Pattern 'BEGIN (RSA|OPENSSH|EC) PRIVATE KEY|ghp_[A-Za-z0-9]{20,}|github_pat_|AKIA[0-9A-Z]{16}|sk-[A-Za-z0-9_-]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}'
```

**R├®sultat attendu** :

- `git status --short` ne montre ni `target/`, ni `data/`, ni `downloads/`, ni `.env`.
- `git check-ignore -v target` affiche la r├¿gle `.gitignore` qui ignore `target/` (ligne `/target/`).
- La recherche de fichiers sensibles ne retourne rien.
- La recherche de secrets dans le diff index├® ne retourne rien.
- Le diff ne contient que du code source, des tests, de la documentation et les fichiers de configuration attendus (`.github/`, `.gitignore`, `.gitattributes`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `src/`, `tests/`, `docs/`, `legacy/`).
- Les seuls binaires versionn├®s sont les ressources graphiques de l'archive (`*.png`, `*.ico`) ; aucun mod├¿le ONNX n'est ajout├® sans Git LFS.

## MT-P0-10 ÔÇö CI verte sur les 3 OS et sanitizers

**Pr├®requis** :

- `.github/workflows/ci.yml` pr├®sent et commit├® sur `V2`.
- Branche `V2` pouss├®e sur `origin`.
- GitHub Actions activ├® sur le d├®p├┤t.
- `gh` authentifi├® (optionnel ; l'interface web suffit).

```powershell
Test-Path .github/workflows/ci.yml
git push origin V2
gh run list --branch V2 --limit 5
```

Puis ouvrir le run le plus r├®cent dans GitHub Actions, ou :

```powershell
$runId = gh run list --branch V2 --limit 1 --json databaseId --jq '.[0].databaseId'
gh run view $runId --log
```

**R├®sultat attendu** :

- `Test-Path` retourne `True`.
- Le workflow se d├®clenche sur le push de `V2`.
- Les jobs suivants sont **tous verts** :
  - `Format` (Ubuntu) : `cargo fmt --all -- --check` ;
  - `Test (ubuntu-latest)`, `Test (macos-15-intel)`, `Test (windows-latest)` : Clippy `-D warnings`, tests, build release ;
  - `Sanitizer (address)` et `Sanitizer (thread)` (Ubuntu, nightly) ;
  - `Miri` (Ubuntu, nightly).
- **UBSan** n'est pas expos├® par `rustc` ; la couverture UB est assur├®e par Miri et les contr├┤les d'overflow (`ADR-002`).
- Aucun job annul├®, aucun job en ├®chec, aucun job bloqu├® en attente.
- Le commit pouss├® est exactement celui qui a ├®t├® v├®rifi├® localement en MT-P0-02 ├á MT-P0-06.

## Phase 1 ÔÇö C┼ôur audio, UI et analyse

### MT-P1-01 ÔÇö Compilation, tests et absence d'allocation

**Pr├®requis** : MT-P0-01 valid├®, d├®pendances syst├¿me Linux install├®es si applicable.

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo test --all-targets --no-default-features
cargo build --release
```

**R├®sultat attendu** :

- fmt et clippy sans avertissement.
- Avec les features par d├®faut : 74 tests verts (67 unitaires, 4 d├®codage, 2 no_alloc, 1 smoke).
- Sans features par d├®faut : 41 tests verts (40 unitaires + 1 smoke) ; `--features audio` couvre le moteur et le d├®codage (74 tests).
- `tests/no_alloc.rs` confirme z├®ro allocation sur 1000 rendus de 512 samples.
- Le binaire release se construit sans erreur.

### MT-P1-02 ÔÇö D├®marrage de la sortie audio et lecture de formats

**Pr├®requis** : un p├®riph├®rique de sortie st├®r├®o f32 est disponible.

1. Lancer `cargo run`.
2. Choisir le backend et le p├®riph├®rique master, puis ┬½ D├®marrer la sortie ┬╗.
3. Charger successivement un WAV, un MP3, un FLAC, un AIFF, un OGG et un M4A.
4. Lire chaque piste avec Play, puis Pause et Stop.

**R├®sultat attendu** :

- La sortie d├®marre et le statut affiche le backend, le taux et le p├®riph├®rique.
- Les six formats sont d├®cod├®s ; un format non pris en charge affiche une erreur sans panic.
- Play/Pause/Stop r├®agissent ; le compteur d'underruns reste ├á z├®ro en lecture normale.
- Le cue au d├®but recharge la piste depuis le d├®but (placeholder Phase 1).

### MT-P1-03 ÔÇö Deux decks, crossfader, EQ et filtre

**Pr├®requis** : MT-P1-02 valid├®, deux pistes charg├®es.

1. Lire les decks A et B simultan├®ment.
2. Balayer le crossfader de A ├á B avec les courbes Smooth, Scratch et Dip.
3. Couper successivement Low, Mid et High sur chaque deck ; v├®rifier le kill complet.
4. Balayer le filtre bipolaire de -1 ├á +1 et la r├®sonance de 0 ├á 1.
5. Activer puis d├®sactiver Thru.

**R├®sultat attendu** :

- Aucun clic brutal ni discontinuit├® audible aux extr├®mit├®s du crossfader.
- Les kills coupent r├®ellement la bande concern├®e ; le retour ├á 0 dB restaure le signal.
- Le filtre att├®nue les aigus (n├®gatif) ou les graves (positif) sans saturation.
- Thru ignore le crossfader et additionne les deux decks.

### MT-P1-04 ÔÇö Limiteur brickwall

**Pr├®requis** : MT-P1-02 valid├®.

```powershell
cargo test limiter -- --nocapture
```

Puis, dans l'UI, pousser master au gain maximal (les volumes de deck ne sont pas expos├®s en Phase 1) avec un sweep sinuso├»dal.

**R├®sultat attendu** :

- Les tests v├®rifient un ceiling de -0,3 dBFS, une latence de 72 frames ├á 48 kHz et l'absence de d├®passement sur impulse et sinuso├»de 4├ù.
- Aucune sortie master ne d├®passe -0,3 dBFS, m├¬me pendant l'attaque.
- Aucun ├®cr├¬tage num├®rique audible.

### MT-P1-05 ÔÇö BPM et tonalit├® sur corpus de 10 morceaux

**Pr├®requis** : 10 morceaux annot├®s (BPM et tonalit├® de r├®f├®rence) disponibles localement.

1. Charger chaque morceau et attendre la fin de l'analyse.
2. Comparer le BPM affich├® ├á la r├®f├®rence (tol├®rance ┬▒0,5 BPM, half/double accept├®).
3. Comparer la tonalit├® et le Camelot ├á la r├®f├®rence.

**R├®sultat attendu** :

- BPM correct sur au moins 9,5/10 morceaux (ÔëÑ 95 %).
- Tonalit├® correcte sur au moins 8/10 morceaux (ÔëÑ 80 %).
- Aucune analyse ne bloque l'UI.

**Statut** : non ex├®cut├®, corpus r├®el absent du d├®p├┤t. Les tests automatis├®s couvrent des signaux synth├®tiques 128/90 BPM et des accords C/A mineur.

### MT-P1-06 ÔÇö Latence et xruns sur 10 minutes

**Pr├®requis** : mat├®riel audio r├®el et pilote du backend.

1. (Non ex├®cutable en Phase 1) le buffer 64/128/256 n'est pas encore expos├®.
2. (Non ex├®cutable en Phase 1) la lecture en boucle est un placeholder non audible.
3. Relever la latence aller-retour et le compteur d'xruns.

**R├®sultat attendu** :

- Latence < 10 ms pour au moins une configuration support├®e.
- Z├®ro xrun sur 10 minutes avec le buffer retenu.
- Aucun drop audio, aucune allocation dans le callback.

**Statut** : non ex├®cut├®. Le choix de buffer n'est pas encore expos├® dans l'UI ; la Phase 1 utilise le buffer du p├®riph├®rique.

### MT-P1-07 ÔÇö Waveforms ├á 60 FPS

**Pr├®requis** : MT-P1-02 valid├®.

1. Charger deux pistes longues et lancer la lecture.
2. Observer le compteur FPS pendant 5 minutes.

**R├®sultat attendu** :

- Moyenne ÔëÑ 60 FPS, sans chute durable pendant les interactions.
- Les waveforms restent coloris├®es low/mid/high et l'overview est cliquable.

**Statut** : non ex├®cut├® ; le compteur FPS est affich├® dans l'UI.

### MT-P1-08 ÔÇö ASIO et JACK

**Pr├®requis** : SDK Steinberg pour ASIO, serveur JACK pour JACK, mat├®riel compatible.

```powershell
$env:CPAL_ASIO_DIR = "C:\chemin\vers\asio-sdk"
cargo build --features asio
```

```bash
cargo build --features jack
```

**R├®sultat attendu** :

- Compilation et d├®marrage avec le backend demand├®.
- Lecture master/cue sans xrun sur le mat├®riel.
- En l'absence de SDK/pilote, le backend est indisponible avec un message clair, sans panic.

**Statut** : non ex├®cut├® ; ASIO/JACK ne sont pas compil├®s par la CI par d├®faut.

## Crit├¿re de sortie de la Phase 0

La Phase 0 est valid├®e lorsque :

- [ ] MT-P0-01 ├á MT-P0-06 passent sur la machine Windows de d├®veloppement.
- [ ] MT-P0-07 confirme les 49 fichiers de l'archive.
- [ ] MT-P0-08 confirme que `main` pointe toujours sur `341929b`.
- [ ] MT-P0-09 ne r├®v├¿le aucun secret ni artefact de build.
- [ ] MT-P0-10 confirme la CI verte sur les 3 OS, les sanitizers et Miri.
- [ ] Le rapport de revue `code-reviewer` est pr├®sent dans `docs/reviews/`.

## Crit├¿re de sortie de la Phase 1

La Phase 1 est valid├®e lorsque :

- [x] MT-P1-01 passe localement (fmt, clippy, 74 tests, no-alloc, build release).
- [x] MT-P1-04 passe automatiquement (limiteur).
- [ ] MT-P1-02, MT-P1-03 et MT-P1-07 sont valid├®s sur la machine de d├®veloppement.
- [ ] MT-P1-05 atteint BPM ÔëÑ 95 % et tonalit├® ÔëÑ 80 % sur un corpus r├®el.
- [ ] MT-P1-06 mesure une latence < 10 ms et z├®ro xrun sur 10 minutes.
- [ ] MT-P1-08 valide ASIO/JACK si le mat├®riel est disponible.
- [x] La coverage est ÔëÑ 60 % sur `audio/` et `analysis/` : `audio/` agr├®gat Ôëê 73,4 % (`backend` 60,57 %, `decode` 63,11 %, `engine` 93,12 %), `analysis/` > 95 % ; le job CI `Coverage` v├®rifie le seuil global testable.
- [x] La CI est verte sur le commit pouss├® (3 OS, sanitizers, Miri) : run `49640231246`, 8/8 jobs verts sur `b8b9467`.
- [x] Les rapports de revue `code-reviewer` sont pr├®sents dans `docs/reviews/` (initiale + suivi approuv├®).

## Report├®s ÔÇö validations mat├®rielles de la Phase 1

**D├®cision utilisateur du 2026-12-15** : la Phase 2 d├®marre sans attendre ces validations, car elles exigent le mat├®riel, le casque et le corpus r├®el de l'utilisateur. La Phase 1 reste **non valid├®e mat├®riellement** ; ces sc├®narios doivent ├¬tre ex├®cut├®s avant toute release ou d├®claration de Phase 1 termin├®e. Les proc├®dures d├®taill├®es restent dans les sections `MT-P1-*` ci-dessus.

- [ ] **MT-P1-02 ÔÇö Sortie audio et formats.** Pr├®requis : p├®riph├®rique st├®r├®o f32. Actions : d├®marrer la sortie, charger WAV, MP3, FLAC, AIFF, OGG et M4A, puis Play/Pause/Stop sur chaque piste. Attendu : backend, taux et p├®riph├®rique affich├®s ; six formats d├®cod├®s ; format invalide rejet├® sans panic ; commandes r├®actives ; underruns ├á z├®ro ; Cue recharge le d├®but.
- [ ] **MT-P1-03 ÔÇö Deux decks, crossfader, EQ, filtre.** Pr├®requis : MT-P1-02 valid├®, deux pistes charg├®es. Actions : jouer A+B, balayer le crossfader avec Smooth/Scratch/Dip, couper Low/Mid/High, balayer le filtre -1ÔåÆ+1 et la r├®sonance, activer Thru. Attendu : aucun clic aux extr├®mit├®s ; kills complets et retour ├á 0 dB ; filtre sans saturation ; Thru additionne les decks sans crossfader.
- [ ] **MT-P1-05 ÔÇö BPM et tonalit├® sur corpus r├®el.** Pr├®requis : 10 morceaux annot├®s (BPM + tonalit├®). Actions : analyser chaque morceau, comparer BPM (┬▒0,5 BPM, half/double accept├®), tonalit├® et Camelot. Attendu : BPM ÔëÑ 9,5/10 (95 %), tonalit├® ÔëÑ 8/10 (80 %), UI non bloqu├®e. Les tests synth├®tiques 90/128 BPM et C/A mineur ne remplacent pas ce corpus.
- [ ] **MT-P1-06 ÔÇö Latence et xruns sur 10 minutes.** Actions : lire deux pistes en boucle pendant 10 min, relever la latence aller-retour et le compteur d'xruns. Attendu : latence < 10 ms sur au moins une configuration support├®e, z├®ro xrun sur 10 min. Le choix de buffer 64/128/256 n'est pas encore expos├® en Phase 1.
- [ ] **MT-P1-07 ÔÇö Waveforms ├á 60 FPS.** Pr├®requis : MT-P1-02 valid├®. Actions : charger deux pistes, jouer et observer le compteur FPS pendant 5 min. Attendu : moyenne ÔëÑ 60 FPS, sans chute durable pendant les interactions.
- [ ] **MT-P1-08 ÔÇö ASIO et JACK.** Pr├®requis : SDK Steinberg, serveur JACK et mat├®riel compatible. Actions : compiler `--features asio`, lancer master/cue sur le mat├®riel, r├®p├®ter avec JACK si disponible. Attendu : lecture master/cue sans xrun. ASIO/JACK ne sont pas compil├®s par la CI par d├®faut.

**D├®j├á valid├®s** : MT-P1-01 (fmt, clippy, 74 tests, no-alloc, build release), MT-P1-04 (limiteur automatique), couverture ÔëÑ 60 % (`audio/` Ôëê 73,4 %, `analysis/` > 95 %), CI verte 8/8 (run `49640231246` sur `b8b9467`) et rapports de revue dans `docs/reviews/`.

## Phase 2 ÔÇö sc├®narios manuels (non valid├®s)

**Statut : partiels.** Le time-stretch/Key Lock, le pitch ┬▒12, le scratch (case + offset), le brake/start, la beatgrid ├®ditable (premier temps, BPM, ancres, tap tempo), le sync tempo + phase approch├®, les hot cues (persist├®s dans un fichier de configuration), le Beat Jump, les loops (manuelle In/Out et longueur 1/32ÔåÆ32 temps), le Loop Roll, le Slip (Flux) et le Slicer 8 tranches sont impl├®ment├®s c├┤t├® code ; les crit├¿res ci-dessous ne sont pas valid├®s mat├®riellement. Les hot cues sont persist├®s dans un fichier TSV du r├®pertoire de configuration ; la beatgrid n'est pas encore persist├®e en base (Phase 3 SQLite).

### MT-P2-01 ÔÇö Key Lock et pitch

**Pr├®requis** : sortie audio active (MT-P1-02), deux morceaux charg├®s.

1. Jouer le deck A ├á 128 BPM, activer Key Lock, monter le pitch ├á +12 demi-tons puis redescendre ├á -12.
2. Couper Key Lock et refaire le geste.
3. Comparer ├á l'oreille et, si possible, mesurer la fr├®quence d'un ton pur.

**R├®sultat attendu** : avec Key Lock, le tempo change sans d├®rive tonale perceptible (cible < 5 cents sur ┬▒20 %, non mesur├®e sur mat├®riel) ; sans Key Lock, le pitch suit la vitesse ; aucun clic brutal. **Statut : non ex├®cut├® mat├®riellement ; test FFT synth├®tique 440 Hz ├á rates 0,8 et 1,2 (< 5 cents) vert.**

### MT-P2-02 - Scratch, Slip et reprise

**Pr├®requis** : piste charg├®e, lecture active. **Note** : l'offset positif est born├® ├á la trame la plus r├®cente ; le scratch arri├¿re est couvert.

1. Activer le scratch, d├®placer rapidement vers l'arri├¿re puis revenir, rel├ócher.
2. V├®rifier l'absence de clic et la reprise de la lecture.
3. Cliquer dans la waveform pour demander un seek ; v├®rifier que la t├¬te de lecture et le son reprennent ├á la position vis├®e.

**R├®sultat attendu** : scratch fluide, pas de clic mesurable, reprise coh├®rente apr├¿s seek (le ring source est vid├® par handshake, le pr├®-roll STFT de 0,15 s ├®vite le silence apr├¿s reset ; le ring de sortie du worker peut encore rejouer ~85 ms d'anciens ├®chantillons). **Statut : non ex├®cut├® mat├®riellement ; tests automatis├®s de continuit├®, d'analyse spectrale synth├®tique (ratio HF < 0,01) et de seek d├®codeur+worker verts.**

### MT-P2-03 ÔÇö Sync tempo + phase et master

**Pr├®requis** : deux morceaux analys├®s avec BPM diff├®rents, charg├®s.

1. Activer ┬½ Sync tempo + phase ┬╗ sur le follower, v├®rifier que le pitch fader du follower est pilot├®.
2. Choisir le master dans le s├®lecteur ┬½ Master auto / Master A / Master B ┬╗ et v├®rifier que le follower suit le bon deck (le couple est g├®r├® par `EngineCommand::SetSync`/`EngineHandle::sync_pair` et affich├® dans la barre de mixage sous la forme ┬½ Sync : Deck X ma├«tre ÔåÆ Deck Y suiveur ┬╗).
3. Changer le pitch du master et v├®rifier que le follower suit.
4. V├®rifier dans chaque panneau de deck l'affichage de la latence interne du stretch (┬½ Latence stretch ÔÇª ms ┬╗, latences d'entr├®e/sortie Signalsmith) ; noter que la latence du p├®riph├®rique n'y est pas incluse.
5. Laisser jouer 60 s et relever l'├®cart de beat.

**R├®sultat attendu** : beats align├®s, d├®rive < 1 ms sur 60 s apr├¿s verrouillage. **Statut : non ex├®cut├® mat├®riellement ; la simulation PI sur 60 s (128 vs 124,2 BPM) v├®rifie une d├®rive < 1 ms. Le BPM des pistes et le mode ma├«tre sont port├®s c├┤t├® moteur (`SetTrackInfo`/`SetSync`, test unitaire vert), et l'UI affiche l'├®tat du couple ma├«tre ÔåÆ suiveur ainsi que les latences internes Signalsmith (test de visibilit├® des atomiques vert). Depuis la revue, la phase utilise une position audible compens├®e (ring de sortie + `input_latency`/`output_latency` Signalsmith), le correcteur PI n'est int├®gr├® que si les deux platines jouent r├®ellement, et une garde emp├¬che toute correction hors lecture ; la latence du p├®riph├®rique r├®el n'est pas mesur├®e, donc le crit├¿re mat├®riel reste ├á confirmer.**

### MT-P2-04 - Brake/start configurable

**Pr├®requis** : piste charg├®e et lecture active. **Note** : les dur├®es sont r├®glables par deck via les sliders ┬½ Brake (ms) ┬╗ et ┬½ Start (ms) ┬╗ (50 ├á 2 000 ms).

1. R├®gler le brake ├á 250 ms puis ├á 1 000 ms, cliquer sur Stop pendant la lecture.
2. V├®rifier que la vitesse d├®cro├«t progressivement jusqu'├á l'arr├¬t, sans clic ni coupure brutale.
3. Recharger la piste et r├®gler le start ├á 50 ms puis ├á 1 000 ms, lancer la lecture.
4. V├®rifier la mont├®e en vitesse progressive et comparable pour les deux r├®glages.

**R├®sultat attendu** : freinage et d├®marrage progressifs sur la dur├®e configur├®e, sans clic ; le deck s'arr├¬te et le consumer est retir├® apr├¿s le freinage. **Statut : non ex├®cut├® ; rampe test├®e unitairement (tests `rate_ramp_starts_and_brakes_in_configured_time` et `brake_stops_after_configured_frames`).**

### MT-P2-05 ÔÇö Beatgrid ├®ditable et premier temps

**Pr├®requis** : deux morceaux charg├®s et analys├®s (BPM et premier temps d├®tect├®s). **Note** : la beatgrid est ├®ditable par deck (premier temps, BPM, ancres, tap tempo) et la phase de sync utilise cette grille.

1. V├®rifier le premier temps et le BPM affich├®s dans chaque deck, puis r├®gler le premier temps sur le premier kick audible et le BPM sur la valeur r├®elle.
2. Ajouter une ancre au temps courant sur un passage dont le tempo change, retirer l'ancre, v├®rifier la continuit├® de la grille.
3. Taper 8 temps sur ┬½ Tap ┬╗ et v├®rifier que le BPM converge vers 120 BPM.
4. Activer le sync phase et v├®rifier que l'alignement visuel des phases reste stable pendant 30 s.

**R├®sultat attendu** : grille align├®e sur le morceau, ├®dition sans saut de phase, tap tempo ├á ┬▒1 BPM, sync phase stable visuellement. **Statut : non ex├®cut├® mat├®riellement ; tests unitaires beatgrid/premier temps verts (phase, ancres, d├®calage, tap tempo).**

### MT-P2-06 - Hot cues et Beat Jump

**Pr├®requis** : piste charg├®e et analys├®e (BPM et dur├®e disponibles).

1. Pendant la lecture, cliquer sur un pad vide pour poser un hot cue ; cliquer ├á nouveau dessus pour revenir ├á sa position. V├®rifier que le seek vise la position enregistr├®e.
2. Renommer le cue dans le s├®lecteur ┬½ Nom du cue ┬╗, puis faire un clic droit sur le pad pour l'effacer.
3. Choisir un pas de Beat Jump (1/2/4/8/16 temps) et cliquer sur ┬½ ÔêÆ ┬╗ ou ┬½ + ┬╗ ; v├®rifier que la position saute du nombre de temps choisi et reste born├®e au d├®but et ├á la fin de la piste.
4. Poser et renommer des cues, fermer puis relancer l'application (ou recharger la m├¬me piste dans un autre deck) : v├®rifier que les cues et leurs noms sont restaur├®s, que ceux d'une autre piste ne sont pas affect├®s et que l'effacement est bien persist├®.

**R├®sultat attendu** : 8 hot cues color├®s par deck, nommables, effa├ºables et persist├®s par piste entre deux lancements ; seek de hot cue et Beat Jump fiables via le handshake d├®codeur/worker (le ring de sortie peut rejouer ~85 ms d'anciens ├®chantillons). **Statut : non ex├®cut├® mat├®riellement ; tests unitaires `HotCueBank`, `beat_jump_target` et persistance TSV, plus test d'int├®gration `hot_cues_survive_a_reload` verts ; red├®marrage r├®el multi-session ├á v├®rifier (MT-P2-06).**

### MT-P2-07 - Loops manuel et longueur 1/32ÔåÆ32 temps

**Pr├®requis** : piste charg├®e et analys├®e (BPM et dur├®e disponibles).

1. Pendant la lecture, cliquer sur ┬½ In ┬╗ puis sur ┬½ Out ┬╗ pour d├®finir une boucle manuelle ; v├®rifier que la lecture revient au point In ├á chaque fin de boucle et que ┬½ Loop off ┬╗ rend la lecture normale.
2. Choisir une longueur de 1/32, 1/4, 1, 4 puis 32 temps, cliquer sur ┬½ Auto ┬╗ et v├®rifier que la boucle couvre la longueur choisie ├á partir de la position courante.
3. V├®rifier visuellement et ├á l'oreille la transition au point de boucle (le wrap passe par un seek d├®codeur/worker et r├®initialise le time-stretch, un l├®ger raccord est possible).

**R├®sultat attendu** : boucle active maintenue sur la plage In/Out ou sur la longueur choisie, sortie propre avec ┬½ Loop off ┬╗, position de boucle visible. **Statut : non ex├®cut├® mat├®riellement ; tests unitaires `loop_range` et test d'int├®gration WAV 440/880 `loop_wraps_work_to_loop_start` verts. Le wrap est v├®rifi├® par blocs (surplus possible Ôëñ 512 trames source) et le ring de sortie peut rejouer ~85 ms d'anciens ├®chantillons au raccord.**

### MT-P2-08 - Loop Roll, Slip et Slicer

**Pr├®requis** : piste charg├®e et analys├®e (BPM et dur├®e disponibles).

1. Choisir une longueur de Loop Roll (1/8, 1/4, 1/2, 1 ou 2 temps), presser ┬½ Roll ┬╗ et maintenir ; v├®rifier que la boucle temporaire se r├®p├¿te, puis presser ┬½ Rel├ócher ┬╗ et v├®rifier que la lecture reprend ├á la position virtuelle correspondant au temps ├®coul├®.
2. Activer ┬½ Slip (Flux) ┬╗, effectuer un scratch avec la case Scratch/le slider d'offset puis revenir ; v├®rifier que le rel├óchement reprend ├á la position virtuelle (horloge Slip bas├®e sur le temps r├®el ├ù taux courant). D├®sactiver Slip et v├®rifier le retour ├á la position virtuelle.
3. D├®finir une boucle active, puis maintenir l'un des 8 boutons Slicer ; v├®rifier que la tranche correspondante boucle pendant l'appui et qu'au rel├óchement la boucle pr├®c├®dente est restaur├®e (ou aucune boucle s'il n'y en avait pas).

**R├®sultat attendu** : Loop Roll et Slip reviennent ├á la position virtuelle sans boucle r├®siduelle, Slicer d├®coupe la r├®gion en 8 tranches momentan├®es et restaure la boucle pr├®c├®dente. Le wrap et les seeks passent par le handshake d├®codeur/worker (le stretch et l'historique sont r├®initialis├®s, le ring de sortie peut rejouer ~85 ms d'anciens ├®chantillons et un l├®ger raccord est possible). **Statut : non ex├®cut├® mat├®riellement ; tests unitaires `SlipClock`, `LoopRoll`, `slice_range` et tests d'int├®gration `loop_roll_release_resumes_at_virtual_target` et `slip_scratch_release_seeks_virtual_target` verts.**

## Phase 3 ÔÇö sc├®narios manuels (non valid├®s)

**Statut : validations automatis├®es/mock├®es vertes ; sc├®narios r├®els ci-dessous non ex├®cut├®s** (mat├®riel/corpus/r├®seau/identifiants requis). L'UI minimale de biblioth├¿que et la persistance SQLite des hot cues/beatgrid sont branch├®es ; aucun r├®sultat r├®el n'est coch├®.

### MT-P3-01 ÔÇö Socle SQLite versionn├®, migrations et hot cues/beatgrid

**Pr├®requis** : build avec la feature `library` (activ├®e par `ui`/`app`), racine de configuration accessible en ├®criture.

1. Ouvrir une base neuve via `Library::open` (r├®pertoire de configuration OS, `seamless/seamless.db`) et v├®rifier `PRAGMA user_version` = 2 et la pr├®sence des tables `tracks`, `tags`, `crates`, `playlist_tracks`, `hot_cues`, `beatgrids`, `beatgrid_anchors`, `history`, `settings`, `covers`, `cache_entries`, `oauth_tokens`.
2. Rouvrir la base et v├®rifier que la migration est idempotente ; forcer une version sup├®rieure et v├®rifier le refus `SchemaTooRecent`.
3. Enregistrer des hot cues avec un nom contenant des accents puis les recharger depuis une nouvelle connexion ; effacer/renommer un cue et v├®rifier la persistance.
4. Lancer l'application avec un ancien `seamless/hot_cues.tsv` contenant des cues : v├®rifier l'import unique vers SQLite, le marqueur `legacy_hot_cues_imported`, puis modifier un cue et red├®marrer pour confirmer que le TSV ne r├®├®crase plus la base. Modifier la beatgrid d'un deck, cliquer l'enregistrement et recharger la m├¬me piste apr├¿s red├®marrage.
5. Couper/renommer le fichier SQLite et v├®rifier le repli TSV des hot cues et l'affichage de l'erreur de biblioth├¿que.

**R├®sultat attendu** : version de sch├®ma ├á 2, tables cr├®├®es, aucune erreur ├á la r├®ouverture, hot cues/beatgrid restitu├®s ├á l'identique et isol├®s par piste, migration TSV unique. **Statut : non ex├®cut├® manuellement ; tests unitaires `migration_creates_tables_and_is_idempotent`, `recent_schema_is_rejected`, `hot_cues_roundtrip_and_isolate_tracks`, `imports_legacy_hot_cues_once`, `beatgrid_roundtrip`, et tests d'int├®gration `sqlite_library_persists_hot_cues_between_connections`, `library_import_search_playlists_and_beatgrid_on_disk` (`tests/library.rs`) verts en m├®moire et sur fichier temporaire.**

### MT-P3-02 ÔÇö Import r├®el, ID3, doublons et pochettes

**Pr├®requis** : dossier de musique r├®el (WAV/MP3/FLAC/OGG/M4A, fichiers avec/sans tags ID3v2.3/v2.4 et pochettes), acc├¿s r├®seau pour MusicBrainz/Cover Art Archive si pochettes en ligne test├®es.

1. Importer un dossier ou plusieurs fichiers/dossiers via la zone « Chemins à importer » (un par ligne) ou le sélecteur « Parcourir… » puis « Importer » de l'UI ; vérifier le rapport scannés/ajoutés/doublons/erreurs et la liste des pistes.
2. Importer ├á nouveau le m├¬me dossier : v├®rifier que tous les fichiers sont compt├®s comme doublons (empreinte SHA-256 ou artiste/titre) et qu'aucune piste n'est dupliqu├®e.
3. V├®rifier titre/artiste/album/dur├®e des MP3 ID3v2.3 et v2.4, ainsi que la pochette stock├®e en base (`covers`) ; couper le r├®seau et v├®rifier que l'import reste fonctionnel avec un avertissement de pochette non bloquant.
4. Importer un corpus d'environ 10 000 fichiers et mesurer la dur├®e totale (< 2 min attendu) et la taille de `seamless.db` (< 500 Mo attendu).

**R├®sultat attendu** : import correct, doublons ignor├®s, m├®tadonn├®es/pochettes restitu├®es, pannes r├®seau non bloquantes ; crit├¿res 10 000 fichiers < 2 min et DB < 500 Mo mesur├®s. **Statut : non ex├®cut├® sur corpus r├®el ; tests unitaires d'import/ID3/doublons/pochettes simul├®es et test d'int├®gration sur fichiers factices verts.**

### MT-P3-03 ÔÇö Recherche, tri, crates et smart playlists

**Pr├®requis** : biblioth├¿que contenant plusieurs pistes avec BPM, tonalit├® et ├®nergie vari├®s.

1. Rechercher par fragments de titre/artiste/album, y compris avec accents et requ├¬te multi-mots ; v├®rifier la recherche floue (sous-cha├«ne/sous-s├®quence).
2. Trier par titre, artiste, BPM, tonalit├®, ├®nergie, dur├®e et date d'ajout, en ordre croissant puis d├®croissant ; v├®rifier la stabilit├® du tri multi-colonnes.
3. Cr├®er une crate, y ajouter/retirer des pistes, red├®marrer et v├®rifier la persistance.
4. Cr├®er une smart playlist (ex. `bpm BETWEEN 120 AND 126 AND key == "8A"` ou `energy >= 7`) ; v├®rifier les pistes retourn├®es et qu'une r├¿gle invalide est refus├®e proprement.

**R├®sultat attendu** : recherche/tri conformes, crates et smart playlists persist├®es, r├¿gles correctement ├®valu├®es. **Statut : non ex├®cut├® manuellement ; tests unitaires de recherche floue/tri/r├¿gles/crates/playlists et test d'int├®gration sur fichier temporaire verts. UI minimale : cr├®ation de crate/smart et liste ; ├®dition compl├¿te des membres/playlists ├á faire.**

### MT-P3-04 ÔÇö Aide ├á la s├®lection, historique et automix

**Pr├®requis** : au moins 5 morceaux analys├®s avec BPM et tonalit├®s Camelot compatibles/vari├®es, sortie audio fonctionnelle.

1. Depuis une piste de r├®f├®rence, v├®rifier les suggestions : BPM ┬▒3 %, tonalit├®s Camelot compatibles prioritaires, score d├®croissant.
2. V├®rifier l'historique apr├¿s lecture de plusieurs pistes (ordre ant├®-chronologique, limite demand├®e).
3. G├®n├®rer un plan automix de 5 morceaux en modes fade, cut et tempo match ; v├®rifier les transitions calcul├®es.
4. ├ëcouter l'encha├«nement r├®el de 5 morceaux (une fois la lecture automix branch├®e) et v├®rifier l'absence de silence/clic et la synchronisation des transitions.

**R├®sultat attendu** : suggestions et plan conformes, historique persist├®, ├®coute automix sans silence/clic. **Statut : non ex├®cut├® ; tests unitaires d'aide ├á la s├®lection/historique/plan automix verts. La lecture automix r├®elle n'est pas branch├®e dans l'UI (bouton ┬½ Automix 5 ┬╗ affiche seulement le nombre de transitions).**

### MT-P3-05 ÔÇö YouTube Music : OAuth, cache, recherche et yt-dlp

**Pr├®requis** : identifiants OAuth Google de test, navigateur, r├®seau, binaire `yt-dlp` install├® dans le `PATH`, compte YouTube Music de test.

1. Lancer le flux OAuth PKCE (URL d'autorisation, consentement, code, ├®change, refresh) et v├®rifier le stockage chiffr├® du token en base ; rouvrir la base et relire le token avec la m├¬me cl├®.
2. V├®rifier qu'une mauvaise cl├® ou un chiffr├® alt├®r├® renvoie `LibraryError::Crypto` sans paniquer.
3. Effectuer une recherche et lister des playlists via l'API YouTube Data r├®elle ; v├®rifier le cache AES-256-GCM.
4. R├®soudre un flux audio via `yt-dlp` en sous-processus sans shell et v├®rifier l'absence de contournement DRM ; couper le r├®seau et v├®rifier les erreurs propres.
5. V├®rifier que l'avertissement CGU YouTube Music est affich├® dans le panneau Biblioth├¿que.

**R├®sultat attendu** : OAuth/cache/recherche/lecture r├®els fonctionnels et avertissement visible. **Statut : non ex├®cut├® (identifiants/r├®seau/yt-dlp requis) ; tests unitaires OAuth PKCE/URL/├®change/refresh, chiffrement tokens/cache, API YouTube et runner yt-dlp mock├®s verts ; avertissement CGU compil├® dans l'UI.**

### MT-P3-06 — Import multi-chemins et sélecteur de fichiers/dossiers

**Prérequis** : dossier de musique réel avec sous-dossiers, quelques fichiers audio et un fichier non audio.

1. Dans l'onglet Bibliothèque, coller plusieurs chemins (fichiers et dossiers) un par ligne, y compris des chemins entre guillemets et une ligne vide, puis cliquer « Importer » : vérifier que seuls les chemins valides sont transmis, que les doublons sont ignorés et que le rapport d'import couvre tous les éléments.
2. Cliquer « Parcourir… » : vérifier que la fenêtre s'ouvre sur un répertoire existant déduit des chemins saisis, que « Parent » et le clic sur un dossier permettent de naviguer, que les fichiers non audio sont masqués et que les dossiers sont listés avant les fichiers.
3. Cocher un ou plusieurs fichiers/dossiers (ou utiliser « Choisir ce dossier »), cliquer « Ajouter la sélection » : vérifier que les chemins sont ajoutés à la zone de texte sans doublons et que « Importer » lance l'import.
4. Tester « Fermer », « Tout désélectionner » et un dossier illisible/supprimé : vérifier l'absence de panique et le message d'erreur français.

**Résultat attendu** : collage multi-chemins et sélection guidée opérationnels, sans nouvelle dépendance, erreurs lisibles. **Statut : non exécuté manuellement ; 5 tests unitaires `ui::library_picker` et tests d'import existants verts localement.**

## Phase 4 ÔÇö effets (4.1 impl├®ment├®, validations r├®elles non ex├®cut├®es)

**Statut : validations automatis├®es vertes ; sc├®narios r├®els ci-dessous non ex├®cut├®s** (mat├®riel audio et mesure CPU requis). Les 15 effets internes, le cha├«nage 3 slots/deck + 3 master, le sampler 4.2, le pipeline Stems 4.3 et la vue Pro 4 platines 4.4 sont branch├®s ; VST3/AU et le s├®parateur Demucs ONNX restent diff├®r├®s (ADR-014/015).

### MT-P4-01 ÔÇö Effets deck et master : ├®coute, dry/wet, limiteur et CPU

**Pr├®requis** : deux morceaux charg├®s sur A/B, sortie audio fonctionnelle, moyen de mesurer la charge CPU du processus audio, sortie master enregistrable ou ├®coutable au casque.

1. Sur chaque deck, activer les 3 slots avec des types diff├®rents parmi les 15 effets et r├®gler Qt├®/Mix de 0 ├á 100 %. ├ëcouter chaque type sur chaque deck puis sur le master : Bypass et Mix ├á 0 restituent le signal sec ; un effet actif avec Qt├®/Mix > 0 produit un changement audible, non silencieux et non satur├®.
2. V├®rifier les 15 types : Filter (passe-bas/passe-haut), Noise (bruit filtr├®), Jet/Space/Flanger/Phaser (modulations), Echo/Delay/Reverb (retards/queue), Bitcrusher/Gate, Roll/Spiral/Trans synchronis├®s au BPM du deck (120 BPM par d├®faut sans analyse).
3. Pendant la lecture, alterner Bypass Ôåö effet actif et d├®placer rapidement Qt├®/Mix : aucun clic, drop, xrun ni saturation. M├¬me avec 3 effets master ├á 100 % wet et volume master ├®lev├®, aucun d├®passement au-del├á du plafond brickwall (-0,3 dBFS) : le limiteur reste le dernier ├®tage.
4. Mesurer l'utilisation CPU du thread audio avec 3 effets actifs par deck + 3 effets master actifs ├á 48 kHz et buffer r├®el : objectif < 5 % du CPU de la machine de r├®f├®rence. Le test automatis├® `cargo test --locked --all-targets --features audio,ui` couvre l'absence d'allocation (`engine_render_with_active_effects_does_not_allocate`).
5. Changer de p├®riph├®rique ou couper/r├®tablir la sortie pendant les effets : pas de panic, compteurs d'erreurs/xruns coh├®rents, replay propre apr├¿s reprise.
6. VST3/AU sandbox├® : non impl├®ment├® ; sc├®nario ├á r├®diger avec l'ADR/licence lors de l'ajout.

**R├®sultat attendu** : les 15 effets et le cha├«nage r├®agissent de fa├ºon audible et contr├┤l├®e, sans clic/saturation/drop, limiteur toujours dernier, CPU audio < 5 %. **Statut : non ex├®cut├® manuellement ; tests unitaires DSP, tests moteur et test `no_alloc` verts en local (voir `docs/reviews/2026-12-19-phase-4-effets.md`).**

### MT-P4-02 ÔÇö Sampler 16 pads ├ù 8 banques, sync BPM et Loop Recorder

**Pr├®requis** : sortie audio active, morceau ├á 120 BPM sur le deck A, samples charg├®s via l'API moteur.

1. Choisir une banque, un mode One-shot/Loop/Gate, le routage Master/Cue et la synchro BPM ; d├®clencher les 16 pads ├á diff├®rents moments : le One-shot s'arr├¬te seul, le Loop boucle, le Gate s'arr├¬te au rel├óchement (clic droit), le curseur Cue n'est audible que rout├® Cue.
2. R├®gler le tempo du deck A et v├®rifier que le pad synchronis├® suit le BPM ma├«tre et d├®marre align├® sur la phase de beat.
3. Lancer ┬½ Capturer 2 s ┬╗ (Loop Recorder Deck A ÔåÆ pad), laisser la capture se terminer, puis d├®clencher le pad : le loop captur├® est audible sans clic.
4. Tests automatis├®s : sampler, moteur (capture Deck/Master, routage, phase) et `no_alloc` avec sampler actif.

**Statut : non ex├®cut├® manuellement ; tests unitaires et moteur verts en local.**

### MT-P4-03 ÔÇö Stems : pipeline OLA, mixage EQ/filtre et Stems EQ

**Pr├®requis** : stems 4 bus g├®n├®r├®s par le s├®parateur disponible ; sortie audio ou analyse hors ligne.

1. S├®parer 30 s de musique avec Demucs v4 htdemucs ONNX Runtime (GPU si disponible, sinon CPU) : mesurer SNR > 40 dB par rapport ├á la r├®f├®rence et v├®rifier un d├®bit ÔëÑ 1├ù temps r├®el.
2. R├®gler gain, EQ 3 bandes et filtre par stem (Vocals, Drums, Bass, Other), activer/d├®sactiver Stems EQ : v├®rifier l'effet audible et l'absence de clic.
3. Tests automatis├®s : reconstruction OLA synth├®tique > 40 dB, 4 bus non silencieux, mixeur EQ/gain/bypass.

**Statut : pipeline et mixeur test├®s localement ; Demucs ONNX et mesures r├®elles non ex├®cut├®s (ADR-014).**

### MT-P4-04 ÔÇö Vue Pro quatre platines, EQ/filtres et stabilit├®

**Pr├®requis** : 4 morceaux charg├®s sur A/B/C/D, sortie multi-canaux ou master + cue.

1. Passer en vue ┬½ Pro 4 ┬╗, charger A/B/C/D, r├®gler volumes, EQ, filtres et effets par deck : C/D restent audibles ind├®pendamment du crossfader A/B, le cue suit la platine s├®lectionn├®e.
2. V├®rifier que le limiteur brickwall reste le dernier ├®tage sur le master avec volume et effets ├®lev├®s.
3. Laisser tourner 4 platines en charge 30 min : aucun xrun, clic, d├®synchronisation ou d├®rive m├®moire.
4. Tests automatis├®s : moteur 4 decks, cue C, filtre/effet C, limiteur, `no_alloc`.

**Statut : tests automatis├®s verts ; validation mat├®rielle 30 min non ex├®cut├®e.**

## Phase 5 ÔÇö Mat├®riel : MIDI/HID, Lua sandbox├®, DVS (validations r├®elles non ex├®cut├®es)

**Statut : code, backend virtuel et tests automatis├®s verts en local ; sc├®narios mat├®riels ci-dessous non ex├®cut├®s.**

### MT-P5-01 ÔÇö Contr├┤leur MIDI/HID virtuel puis DDJ-400 r├®el, Learn, LED et ├®crans

**Pr├®requis** : sortie audio active, DDJ-400 (ou contr├┤leur compatible) branch├®, `midir`/`hidapi` int├®gr├®s via ADR-017, ├®crans et LEDs fonctionnels.

1. Dans le panneau Contr├┤leurs, v├®rifier le backend virtuel DDJ-400 : simuler Note 11 (lecture deck A), CC 7 (pitch), CC 20 (effet) et Note 36 (sampler) ; les actions doivent suivre le mapping JSON et ├¬tre journalis├®es sans allocation dans le callback audio.
2. MIDI Learn : armer ┬½ Lecture Deck A ┬╗ ou un effet, envoyer un Note/CC physique, v├®rifier l'├®criture du JSON puis recharger l'application et confirmer que le contr├┤le fonctionne toujours.
3. Modifier le fichier de mapping hors application et v├®rifier le hot-reload ; tester LED feedback (Note On/Off) et les ├®crans Pioneer/Denon/Numark sur mat├®riel r├®el.
4. Simuler/injecter des rapports HID et v├®rifier la d├®tection d'├®v├®nements ; sur mat├®riel, v├®rifier l'├®num├®ration des ports et l'absence de messages perdus.
5. Tests automatis├®s : `tests/controller_phase5.rs` (DDJ-400 virtuel, Learn persistant, hot-reload, LEDs, ├®crans 3 marques, HID virtuel).

**Statut : non ex├®cut├® sur mat├®riel r├®el ; tests d'int├®gration virtuels verts en local (ADR-017).**

### MT-P5-02 ÔÇö Scripts Lua 5.4 sandbox├®s et quota d'instructions

**Pr├®requis** : feature `controllers`/`app`, script dans le panneau Contr├┤leurs.

1. Ex├®cuter un script `on_event` qui mappe des ├®v├®nements contr├┤leur virtuels vers `deck.play`, `deck.setPitch`, `fx.setParam`, `sampler.trigger` ; v├®rifier les actions produites hors callback audio.
2. V├®rifier que `os`, `io`, `package`, `debug`, `dofile`, `loadfile`, `load` et `require` sont indisponibles ; lancer une boucle infinie et v├®rifier l'arr├¬t par quota d'instructions sans figer l'UI.
3. Tests automatis├®s : `controller::lua` (globals retir├®s, boucle infinie stopp├®e, mapping ├®v├®nements, bornage) et `tests/controller_phase5.rs`.

**Statut : non ex├®cut├® avec des scripts utilisateur r├®els ; tests automatis├®s verts en local (ADR-016).**

### MT-P5-03 ÔÇö DVS : timecode synth├®tique et validation r├®elle Serato/Traktor/VirtualDJ

**Pr├®requis** : platine vinyle/CDJ ou source timecode r├®elle, carte phono/sortie casque, protocoles r├®els disponibles.

1. Dans le panneau Contr├┤leurs, g├®n├®rer 1 s de timecode synth├®tique pour Serato, Traktor et VirtualDJ (vitesses 0,5/1,0/1,5) et v├®rifier position, pitch, vitesse et confiance ; le d├®codeur ne doit pas allouer.
2. Sur mat├®riel r├®el, brancher l'entr├®e phono et v├®rifier le d├®codage des timecodes Serato/Traktor/VirtualDJ, la pr├®cision < 2 ms, le scratch, la face A/B et l'absence de saut de position.
3. Couper le signal et v├®rifier que la position reste stable sans saut ; ajouter du bruit et v├®rifier la confiance.
4. Tests automatis├®s : `dvs` (3 formats ┬▒1 ms, streaming, bruit, silence/NaN) et `tests/no_alloc.rs` (test DVS).

**Statut : synth├®tique et `no_alloc` verts ; protocoles r├®els, carte phono et entr├®e mat├®rielle non impl├®ment├®s/valid├®s.**

## Phase 6 ÔÇö enregistrement, diffusion, vid├®o, karaok├® (impl├®ment├® localement, validations r├®elles non ex├®cut├®es)

**Statut : tests automatis├®s verts en local ; sc├®narios r├®els ci-dessous non ex├®cut├®s (serveur Icecast/Shoutcast, OBS, GPU/d├®codage vid├®o, ├®coute karaok├® requis).** Les prises master, encodeurs WAV/MP3/FLAC, `.cue`, client HTTP de diffusion, pipeline vid├®o CPU de r├®f├®rence, parseur CD+G et panneau UI Phase 6 sont branch├®s ; d├®codage r├®el des conteneurs vid├®o et backends GPU restent diff├®r├®s (ADR-018/019).

### MT-P6-01 ÔÇö Enregistrement master WAV 24-bit / MP3 320 / FLAC, `.cue` et absence de drop

**Pr├®requis** : deux morceaux charg├®s A/B, sortie audio fonctionnelle, espace disque suffisant, outil d'├®coute/DAW capable d'ouvrir WAV 24-bit/FLAC/MP3.

1. Ouvrir le panneau ┬½ Phase 6 ÔÇö Enregistrement, Diffusion, Vid├®o, Karaok├® ┬╗, choisir WAV 24-bit, un chemin relatif ou utilisateur et un titre, puis ┬½ D├®marrer l'enregistrement master ┬╗.
2. Jouer du son sur A/B et d├®placer le crossfader pendant au moins 30 s ; cliquer ┬½ Marquer ┬╗ avec un titre de piste ├á quelques reprises, puis ┬½ Arr├¬ter et ├®crire le `.cue` ┬╗.
3. V├®rifier que le WAV fait 24 bits/48 kHz st├®r├®o, que le nombre de trames correspond ├á la dur├®e sans trou/drop, que le `.cue` r├®f├®rence le bon fichier et contient `TRACK 01/02ÔÇª` et les `INDEX 01` aux positions des marques.
4. R├®p├®ter avec MP3 320 et FLAC ; d├®coder les trois fichiers dans un lecteur/DAW et v├®rifier la dur├®e, le niveau, l'absence de coupure au d├®marrage/arr├¬t et la coh├®rence du `.cue`.
5. Laisser une session longue (plusieurs minutes) en FLAC et surveiller la m├®moire : `flacenc` accumule les ├®chantillons jusqu'├á l'arr├¬t (limite document├®e ADR-018).

**R├®sultat attendu** : trois formats lisibles, aucun drop, `.cue` valide, niveau master limit├®. **Statut : non ex├®cut├® manuellement ; tests d'int├®gration locaux verts (WAV 24-bit + `.cue`, FLAC et MP3 d├®cod├®s par Symphonia, rejet d'index de prise invalide) et `no_alloc` avec prise master. Session longue/m├®moire FLAC non mesur├®es.**

### MT-P6-02 ÔÇö Diffusion Icecast/Shoutcast r├®elle et capture OBS

**Pr├®requis** : serveur Icecast ou Shoutcast accessible (h├┤te/port/montage/mot de passe source), client d'├®coute (VLC ou navigateur), OBS Studio install├®.

1. D├®marrer Icecast (ou Shoutcast), configurer dans le panneau Phase 6 le protocole, l'h├┤te, le port, le montage, le mot de passe et le nom ; cliquer ┬½ D├®marrer la diffusion MP3 320 ┬╗.
2. Ouvrir l'URL du montage dans VLC/navigateur : le flux doit ├¬tre audible, non silencieux, sans clic ni coupure, avec le bon d├®bit et le nom de station si le serveur l'affiche.
3. Tester un mauvais mot de passe : la diffusion doit ├¬tre refus├®e avec une erreur HTTP 401 visible, sans paniquer l'application.
4. Dans OBS, ajouter une ┬½ Source navigateur ┬╗ ou ┬½ Source m├®dia ┬╗ pointant vers l'URL du flux (ou capturer la sortie master) ; v├®rifier l'audio dans le mixeur OBS, enregistrer/streamer 1 min et contr├┤ler l'image et le son.
5. Arr├¬ter la diffusion puis la red├®marrer ; v├®rifier que le serveur ferme proprement et que les compteurs de d├®passements restent nuls en fonctionnement nominal.

**R├®sultat attendu** : flux Icecast/Shoutcast audible, auth et m├®tadonn├®es correctes, capture OBS fonctionnelle. **Statut : non ex├®cut├® (serveur et OBS requis) ; test d'int├®gration local vert avec serveur Icecast mock├® (flux MP3 d├®cod├® et rejet HTTP 401), capture OBS document├®e ici seulement.**

### MT-P6-03 ÔÇö Conteneurs MP4/MKV/AVI/MOV, d├®codage vid├®o r├®el et backends GPU

**Pr├®requis** : fichiers MP4, MKV, AVI et MOV r├®els (H.264/HEVC etc.), GPU et pilotes OpenGL/Vulkan/DirectX disponibles, ├®cran suppl├®mentaire pour le plein ├®cran d├®di├®.

1. Dans le panneau Phase 6, saisir le chemin de chaque fichier et cliquer ┬½ Sonder ┬╗ : v├®rifier la d├®tection du conteneur et les erreurs propres pour un fichier inconnu/absent.
2. Tenter la lecture r├®elle des quatre conteneurs et v├®rifier le d├®codage vid├®o effectif : **non impl├®ment├® dans cette build** (seul le sondage existe, ADR-019) ; noter le r├®sultat pour la suite.
3. Lorsque le backend GPU sera branch├®, basculer successivement OpenGL, Vulkan et DirectX et v├®rifier l'absence de corruption, la fluidit├® et le plein ├®cran sur l'├®cran d├®di├®.
4. Mesurer la synchronisation vid├®o/audio avec un clap ou un compteur de trames : objectif ┬▒1 frame.

**R├®sultat attendu** : conteneurs identifi├®s, d├®codage/GPU r├®els fonctionnels, sync ┬▒1 frame. **Statut : non ex├®cut├® ; sondage et pipeline CPU synth├®tique test├®s localement. D├®codage MP4/MKV/AVI/MOV r├®el, backends GPU r├®els et plein ├®cran d├®di├® restent ├á faire.**

### MT-P6-04 ÔÇö Transitions synchronis├®es au crossfader, LUT, flou, glitch et visualiseur FFT

**Pr├®requis** : deux sources vid├®o avec rep├¿res visuels (une fois le d├®codage r├®el disponible), fichier LUT `.cube`, audio actif.

1. R├®gler la transition sur Coupe/Fondu/Balayage/Glitch et d├®placer le crossfader A/B : l'image doit suivre la position du crossfader sans d├®calage perceptible ; v├®rifier aussi l'aper├ºu CPU synth├®tique du panneau.
2. Charger une LUT `.cube` puis la retirer : les couleurs doivent changer de fa├ºon coh├®rente et revenir ├á l'├®tat initial ; tester un fichier LUT invalide et v├®rifier le message d'erreur.
3. R├®gler flou (0 ├á 8) et glitch (0 ├á 1) : l'effet doit ├¬tre visible, born├® et sans plantage ; activer/d├®sactiver le visualiseur FFT et v├®rifier que les barres r├®agissent au spectre audio.
4. Cliquer ┬½ Plein ├®cran ┬╗ puis quitter : la fen├¬tre bascule correctement ; v├®rifier ensuite une sortie d├®di├®e sur second ├®cran lorsque disponible.

**R├®sultat attendu** : transition synchronis├®e, shaders LUT/flou/glitch visibles et visualiseur FFT r├®actif. **Statut : non ex├®cut├® visuellement ; tests unitaires LUT/flou/glitch/FFT/transition et test d'int├®gration pipeline verts localement. Rendu GPU r├®el et synchronisation ┬▒1 frame ├á confirmer.**

### MT-P6-05 ÔÇö Karaok├® MP3+G / CDG r├®el lisible

**Pr├®requis** : couple r├®el `chanson.mp3` + `chanson.cdg` (m├¬me radical), sortie audio active, accents/paroles connus.

1. Dans le panneau Phase 6, charger le chemin du MP3 ou du CDG : v├®rifier le nombre de paquets et la d├®tection de la paire ; tester un couple manquant et v├®rifier l'erreur.
2. Cliquer ┬½ Lancer sur la platine A ┬╗ : la musique doit d├®marrer sur A et l'image karaok├® 300├ù216 doit afficher les paroles aux bons moments, avec couleurs, bordure, d├®filement et transparence corrects.
3. V├®rifier la synchronisation paroles/chant sur plusieurs minutes, puis ┬½ Arr├¬ter la platine A ┬╗ et relancer ; v├®rifier qu'aucun paquet n'est perdu et que l'affichage reste lisible.
4. Tester un CDG bidon (taille non multiple de 24) : erreur explicite sans panique.

**R├®sultat attendu** : paroles lisibles et synchronis├®es avec l'audio. **Statut : non ex├®cut├® avec un vrai MP3+G ; tests unitaires CDG (tuile/timeline/taille) et test d'int├®gration rendu verts localement. Lecture audio/visuelle r├®elle ├á valider.**

## ├Ç compl├®ter aux phases suivantes

Ces sc├®narios ne sont **pas** valid├®s ├á ce jour ; ils seront r├®dig├®s avec leurs pr├®requis, commandes et r├®sultats attendus au moment de la phase correspondante.

| Phase | Sc├®narios ├á ajouter |
| --- | --- |
| Phase 1 ÔÇö C┼ôur audio, UI, analyse | Sc├®narios MT-P1-01 ├á MT-P1-08 ci-dessus |
| Phase 2 - Pr├®cision et performance | MT-P2-01 ├á MT-P2-08 ci-dessus |
| Phase 3 ÔÇö Biblioth├¿que et streaming | Sc├®narios MT-P3-01 ├á MT-P3-06 ci-dessus |
| Phase 4 ÔÇö Effets, sampler, stems | MT-P4-01 ├á MT-P4-04 ci-dessus ; validations r├®elles (CPU, ├®coute, SNR Demucs, stabilit├® 30 min) ├á ex├®cuter sur mat├®riel |
| Phase 5 ÔÇö Mat├®riel | MT-P5-01 ├á MT-P5-03 ci-dessus ; validations r├®elles (DDJ-400/LEDs/├®crans, carte phono, timecodes propri├®taires, latence < 2 ms) ├á ex├®cuter sur mat├®riel |
| Phase 6 ÔÇö Enregistrement, vid├®o, broadcast | MT-P6-01 ├á MT-P6-05 ci-dessus ; validations r├®elles (Icecast/Shoutcast + OBS, d├®codage GPU MP4/MKV/AVI/MOV, sync ┬▒1 frame, karaok├® MP3+G) ├á ex├®cuter sur mat├®riel |

## Phase 7 — Bêta club : télémétrie, checklist matérielle, packaging

**Statut : code, tests automatisés et documentation locaux ; validations matérielles/OS/signature ci-dessous non exécutées.**

### MT-P7-01 — Diagnostics locaux en conditions réelles

**Prérequis** : sortie audio réelle, 2 à 4 platines, sampler et prises master actifs, panneau Diagnostics ouvert.

1. Lancer une session de 10 min avec lecture, effets et prises master ; vérifier que le panneau Diagnostics affiche buffer, limiteur, latences internes connues, slots occupés et compteurs.
2. Provoquer/observer un incident (changement de périphérique, saturation ou underrun) : le journal circulaire doit décrire le delta et le compteur concerné sans bloquer l'UI ni le callback.
3. En fin de session sans incident, `error_total()` doit rester à zéro et le journal vide. Remplir le tableau de mesures de `docs/phase-7-todo.md` (latence réelle < 10 ms, zéro xrun/underrun).

**Résultat attendu** : mesures réelles conformes sur au moins une machine club par OS cible. **Statut : non exécuté sur matériel/club réel ; `tests/diagnostics.rs` et `tests/no_alloc.rs` verts en local.**

### MT-P7-02 — Checklist matérielle et session club 30 min

**Prérequis** : matériel DJ, sortie audio, 4 platines chargées, samples et prises master configurés.

1. Suivre la checklist de `docs/phase-7-todo.md` (périphériques, latence, xruns, effets, stems, sampler, hot cues, bibliothèque, enregistrement).
2. Lancer une session 4 platines + sampler + prises master de 30 min : aucun xrun, underrun, erreur device, drop ou dérive mémoire.
3. Vérifier l'écoute, la stabilité de la sync et le rendu UI en charge (60 FPS).

**Résultat attendu** : session complète sans incident et tableau rempli. **Statut : non exécuté (matériel réel requis).**

### MT-P7-03 — Packaging, archives et signature multi-OS

**Prérequis** : machines vierges Windows/macOS/Linux, certificats Authenticode/codesign/notarytool et clés GPG pour les signatures.

1. Exécuter `scripts/build-release.ps1` sous Windows et `scripts/build-release.sh` sous Linux/macOS ; extraire les archives sur une machine sans Rust et lancer l'application.
2. Vérifier la présence du binaire, de `README.md`, `LICENSE`, du SHA-256 et de la version.
3. Signer/notariser les paquets (Authenticode Windows, codesign + notarytool + stapler macOS, paquets/SHA-256/GPG Linux) et vérifier l'ouverture sans avertissement de sécurité.
4. Valider le workflow CI de release et la publication d'artefacts (non encore créé).

**Résultat attendu** : archives testées et signées sur les trois OS. **Statut : non exécuté ; scripts et `docs/packaging.md` fournis, aucune signature réelle.**

### MT-P7-04 — Thème clair, préférences persistantes et sauvegarde portable

**Prérequis** : application lancée, répertoire de configuration OS accessible, quelques pistes importées avec crates et playlists (dont une playlist intelligente), mapping MIDI éventuel.

1. Ouvrir `Racks > Préférences / Sauvegarde`, basculer le thème entre Sombre et Clair : vérifier la lisibilité des textes, accents, boutons, VU-mètres et formes d'onde, puis redémarrer l'application pour confirmer la persistance du thème.
2. Modifier la vue (Starter 2 / Pro 4), la banque et le mode du sampler, les réglages Stems : vérifier la mise à jour de `preferences.json` dans le dossier de configuration OS. Remplacer ce fichier par un JSON corrompu puis redémarrer : l'application doit retomber sur les valeurs par défaut sans paniquer.
3. Effectuer un MIDI Learn puis vérifier la présence et la mise à jour de `mapping.json` dans `<config>/seamless/` (aucun fichier temporaire lié au PID) et sa persistance après redémarrage.
4. Laisser le chemin de sauvegarde par défaut puis cliquer `Sauvegarder` : vérifier le JSON lisible (`format: seamless-backup`, `version: 1`, sections `preferences`, `mapping`, `collections`) et l'absence de secrets (jetons OAuth/YouTube, mots de passe).
5. Modifier thème, préférences, crates et playlists, cocher la confirmation de remplacement puis cliquer `Restaurer` : vérifier le remplacement complet (membres ordonnés, règles des playlists intelligentes) et le message de bilan. Recommencer sans cocher la confirmation (refus explicite) puis avec un fichier invalide ou une version inconnue (erreur lisible, état inchangé).

**Résultat attendu** : thème clair/sombre lisible et persistant, préférences et mapping conservés dans la configuration OS, sauvegarde/restauration complète et validations d'erreur explicites. **Statut : non exécuté manuellement ; tests unitaires et d'intégration locaux verts, validation visuelle réelle du thème clair et restauration sur machine vierge restant à faire.**

## Auto-DJ — exécution automatique de la file

**Statut : cœur et orchestrateur UI implémentés, tests unitaires/intégration locaux à valider ; scénarios réels, écoute, matériel et session club ci-dessous non exécutés.** Les transitions utilisent les commandes existantes du moteur hors callback audio ; le limiteur brickwall master reste toujours le dernier étage.

### MT-AUTODJ-01 — Démarrage d'une file, premier morceau et arrêt propre

**Prérequis** : sortie audio active, bibliothèque locale avec au moins deux pistes importées et analysées (BPM/clé/énergie), une crate ordonnée ou une playlist.

1. Ouvrir `Racks > Auto-DJ`, choisir la crate, le mode `Ordre de la file`, une transition `Fondu` et un fondu de 4 s, puis cliquer `Démarrer`.
2. Vérifier le passage `Préparation` → `Lecture`, le démarrage effectif du premier morceau sur A, l'affichage du morceau courant et du suivant préchargé, l'enregistrement dans l'historique et les notices du journal.
3. Cliquer `Arrêter` pendant la lecture : vérifier le fondu de sortie, l'arrêt des decks A/B, le retour `Inactif`, la restauration des réglages manuels mémorisés (crossfader, courbe, volumes, EQ bas, pitch, sync) et la persistance de la configuration/file après redémarrage.
4. Tester `Démarrer` avec moins de deux pistes lisibles ou sans sortie audio : refus explicite sans commande moteur.

**Résultat attendu** : enchaînement propre sans coupure ni allocation dans le callback, état/journal cohérents, réglages restaurés. **Statut : non exécuté manuellement ; tests unitaires du cœur et de l'exécuteur à compléter localement.**

### MT-AUTODJ-02 — Sélection Smart, double/half-time et anti-répétition

**Prérequis** : crate avec plusieurs pistes de BPM, tonalités Camelot, énergies et dates d'ajout différentes ; historique récent contenant une piste jouée il y a moins de 45 min.

1. Choisir `Choix automatique` avec poids par défaut, lancer puis laisser l'Auto-DJ enchaîner au moins quatre morceaux.
2. Vérifier dans le panneau le score, le delta BPM, la compatibilité de clé et la raison de chaque sélection ; contrôler que la piste récente n'est pas rejouée avant `min_repeat_minutes`.
3. Régler `anti_repeat_count` et `min_repeat_minutes`, activer/désactiver `allow_loop` : vérifier les cascades de repli 1 à 4, l'absence de répétition immédiate et le comportement en fin de file.
4. Tester des candidats à 70/140/280 BPM : vérifier la normalisation double/half-time et un choix déterministe (même graine/configuration, même résultat).

**Résultat attendu** : sélections cohérentes et reproductibles, aucune répétition interdite. **Statut : non exécuté manuellement ; tests unitaires de sélection et test d'intégration SQLite locaux.**

### MT-AUTODJ-03 — Transitions Auto : Fade, Cut, TempoMatch et échange de basses

**Prérequis** : paires de morceaux avec BPM/beatgrids compatibles ou incompatibles, morceaux courts (< 15 s) et morceaux calmes/énergiques.

1. En politique `Auto`, vérifier que BPM + beatgrids compatibles donnent `TempoMatch` avec sync, que l'absence d'analyse ou un écart > 6 demi-tons donne `Fade`, et que durée min < 15 s ou fin de piste donne `Cut`.
2. Vérifier la durée quantifiée sur mesures (4 temps), l'entrée calée sur beatgrid/hot cues et l'absence d'échange de basses si analyse entrante absente, durée < 2 s ou morceau trop court.
3. Pendant un `Fade` ou `TempoMatch` ≥ 2 s avec analyse disponible, vérifier les rampes de basses (deck sortant puis entrant) et le fondu au crossfader ; à la fin, vérifier l'arrêt du sortant et la bascule du courant.
4. Forcer chaque politique fixe (`Fondu`, `Coupe`, `TempoMatch`) : vérifier `TempoMatch` dégradé en fondu si BPM manquant, et comportements `Cut`/`Fade` sans démarrage du deck sortant.

**Résultat attendu** : mode, durée, points d'entrée/sortie et échange de basses conformes au tableau §4.2 ; aucune coupure sèche. **Statut : non exécuté à l'écoute ; tests unitaires de planification locaux.**

### MT-AUTODJ-04 — Préchargement, hot cues, beatgrid et durée maximale

**Prérequis** : morceau courant long (> 6 min) avec hot cue de sortie (`outro`/`mix out`/`fin`) ou beatgrid, morceau suivant analysé, `max_track_seconds` configuré.

1. Lancer l'Auto-DJ et vérifier que le morceau suivant est chargé sur le deck inactif avant le début du fondu, sans perturber la lecture courante.
2. Vérifier que la sortie respecte le hot cue de sortie sinon `max_track_seconds - fade` (borné à la durée réelle), avec repli sur la durée si durée inconnue.
3. Vérifier que le seek d'entrée du morceau suivant est acquitté (`PlaybackControl`) et que le fondu démarre au bon repère ; tester un fichier suivant supprimé/illisible : préchargement abandonné, nouveau candidat ou erreur, sans arrêter le courant.
4. Configurer `max_track_seconds` à 300 s et un morceau de 10 min : vérifier la sortie au plus près de la borne sans dépasser la fin du morceau.

**Résultat attendu** : préchargement effectif, points d'entrée/sortie calés, aucune interruption du morceau courant. **Statut : non exécuté sur audio réel ; tests unitaires de planification locaux.**

### MT-AUTODJ-05 — Pause, reprise, prise de main manuelle et reprise Auto-DJ

**Prérequis** : Auto-DJ en cours de lecture sur A/B, clavier focus sur la fenêtre et contrôles MIDI/UI accessibles.

1. Cliquer `Pause` (ou `Maj+Échap`) : vérifier l'arrêt des decks A/B, l'état `Pause`, le gel du compte à rebours et l'absence de toute nouvelle commande Auto-DJ.
2. Attendre quelques secondes puis `Reprendre` : vérifier la reprise du deck actif, la conservation de la phase/position et le décalage des échéances de session.
3. Cliquer `Prendre la main` (ou `Échap`) puis modifier manuellement crossfader/volume/pitch pendant un fondu : vérifier le passage immédiat en `Reprise manuelle` (< 50 ms), la restauration des réglages mémorisés et l'arrêt de toute écriture Auto-DJ.
4. Réarmer l'Auto-DJ par `Reprendre`/`Démarrer` après takeover et vérifier la reprise sur l'état courant.

**Résultat attendu** : reprise manuelle immédiate et sans lutte, reprise Auto-DJ explicite. **Statut : non exécuté manuellement ; tests unitaires de machine à états locaux.**

### MT-AUTODJ-06 — Fondu d'urgence, fin de set et erreurs

**Prérequis** : Auto-DJ actif, durée cible de set configurée (30/60 min), scénario d'erreur de chargement ou de sortie.

1. Pendant une transition, déclencher `Fondu d'urgence` (ou `F9`) : vérifier la rampe de 1,5 s des volumes vers 0, puis `Stop` A/B et retour `Inactif`, sans clic ni pic au-delà du limiteur.
2. Atteindre la durée cible : vérifier que le morceau courant n'est pas coupé en plein milieu, puis fondu de sortie et `Inactif`.
3. Provoquer/observer une fin de file sans boucle : `Arrêter` propre avec fondu ; avec `allow_loop`, vérifier le rebouclage en sautant les derniers morceaux selon `anti_repeat_count`.
4. Tester un échec répété de chargement (`max_load_attempts`) : état `Erreur` explicite, boutons `Réessayer`/`Arrêter`, puis vérifier que `Réessayer` repart du début de file et que `Fondu d'urgence` reste disponible.

**Résultat attendu** : sécurité sonore et sortie propre dans tous les cas, erreurs récupérables. **Statut : non exécuté manuellement ; tests unitaires d'urgence/erreurs locaux.**

### MT-AUTODJ-07 — Fichiers illisibles, supprimés ou file épuisée

**Prérequis** : file de 3–4 pistes importées, dont une à supprimer/renommer avant et pendant la session, et une corrompue.

1. Au démarrage, retirer un fichier d'une crate/playlist : vérifier la notice d'indisponibilité, l'exclusion de la piste et le refus si moins de deux pistes lisibles restent.
2. Pendant la lecture, supprimer le fichier du prochain morceau ou simuler un décodeur en échec : vérifier le saut vers le candidat suivant, l'historique non pollué et la continuité du morceau courant.
3. Épuiser la file avec `allow_loop = false` : vérifier le fondu de sortie et `Inactif` ; avec `allow_loop = true`, vérifier le rebouclage et l'anti-répétition.
4. Vérifier que chaque saut/échec est visible dans le journal (5 dernières décisions) et les statistiques de session.

**Résultat attendu** : résilience aux fichiers manquants/illisibles, file cohérente et journalisée. **Statut : non exécuté manuellement ; tests de persistance/résolution locaux.**

### MT-AUTODJ-08 — Synchronisation tempo/phase et repli en cas d'échec

**Prérequis** : deux morceaux avec beatgrids et BPM proches (TempoMatch possible), puis un cas avec écart de phase important ou underrun simulé.

1. Lancer une transition `TempoMatch` : vérifier l'activation `SetSyncMode`, le calage pitch/phase, l'erreur de phase en ms et l'absence de dérive audible sur toute la durée du fondu.
2. Configurer un timeout de sync très court ou un beatgrid incohérent : vérifier le message de repli et le passage automatique en `Fade` si le verrouillage échoue.
3. Provoquer/coupler un arrêt du deck entrant ou un underrun pendant le fondu : vérifier l'abandon de transition avec rampe de retour vers le sortant ≤ 300 ms, puis fondu d'urgence si nécessaire.
4. Vérifier qu'aucune commande de sync ne reste active après la transition et que la sync manuelle mémorisée est restaurée à l'arrêt.

**Résultat attendu** : synchronisation stable ou repli propre, aucun blocage de l'audio. **Statut : non exécuté sur audio réel ; tests unitaires de machine à états locaux.**

### MT-AUTODJ-09 — Persistance des réglages, redémarrage et résilience SQLite

**Prérequis** : application lancée, base SQLite locale accessible, au moins deux pistes ; sauvegarde préalable éventuelle.

1. Configurer source crate/playlist, mode Smart, politique `Auto`/fixe, fondu, quantification, boucle, durée cible et poids ; vérifier l'écriture dans `settings` (`auto_dj.config.v1` et `auto_dj.queue.v1`) et relancer l'application : la configuration et la file sont restaurées avec le même curseur.
2. Modifier puis rouvrir la file et vérifier que les identifiants inconnus/SQLite corrompu retombent proprement sur les valeurs par défaut sans panique.
3. Vérifier que la sauvegarde portable `seamless-backup` n'inclut pas de secrets et que les réglages/pistes restent cohérents après restauration.
4. Tester uit changement de thème/OS pendant l'Auto-DJ : le panneau reste lisible en clair/sombre, les notices et l'état sont à jour.

**Résultat attendu** : persistance fiable et tolérante aux états corrompus. **Statut : non exécuté manuellement ; tests d'intégration SQLite locaux.**

### MT-AUTODJ-10 — Session longue en conditions club réelles

**Prérequis** : machine club, sortie audio réelle, interface DJ/MIDI éventuelle, 30 morceaux variés (courts, longs, calmes, énergiques, hot cues/beatgrids partiels), écoute casque/monitoring et chronomètre.

1. Lancer un set Auto-DJ de 30 min avec transitions `Auto`, puis un second de 10 min avec prises master/enregistrement actifs : vérifier 0 xrun/underrun/drop, absence de dérive mémoire, CPU raisonnable et UI à 60 FPS.
2. Contrôler à l'écoute les enchaînements, l'échange de basses, les points de mix et la stabilité de la sync ; vérifier que le limiteur brickwall master reste le dernier étage et que le master ne dépasse pas -0,3 dBFS (oscilloscope/analyseur).
3. Interrompre volontairement par `Prendre la main`, `Pause`, `Fondu d'urgence` à plusieurs moments des transitions : mesurer la réactivité (< 50 ms pour takeover), la restauration des réglages et l'absence de clic.
4. Remplir le tableau de mesures de `docs/phase-7-todo.md` pour cette session Auto-DJ et noter les limites (pas de garantie set sans surveillance, cf. §8).

**Résultat attendu** : session club longue stable, mesurée et prise en main immédiate. **Statut : non exécuté ; nécessite matériel/écoute réels — validations restant `[ ]`.**