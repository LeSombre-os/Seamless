# Tests manuels — Seamless V2

## Périmètre

Ce document couvre **uniquement la Phase 0** : fondations du projet Rust, chaîne d'outils, archive de la v1.2.1, hygiène Git et CI. Les scénarios audio, UI et bibliothèque seront ajoutés aux phases suivantes (voir la dernière section).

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
cargo clippy --all-targets --all-features -- -D warnings
```

**Résultat attendu** : compilation terminée, code de sortie `0`, aucun avertissement. Toute remarque Clippy est traitée comme une erreur (`-D warnings`).

## MT-P0-04 — Tests

**Prérequis** : MT-P0-01 validé.

```powershell
cargo test --all-targets --all-features
```

**Résultat attendu** :

- `3 passed; 0 failed` : 2 tests unitaires dans `src/lib.rs` (`version_is_not_empty`, `product_name_is_seamless`) et 1 test d'intégration dans `tests/smoke.rs` (`version_matches_crate_metadata`).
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

**Résultat attendu** : la console affiche exactement `Seamless v0.1.0`, puis le programme se termine avec le code `0`. La version provient de `Cargo.toml` (`version = "0.1.0"`).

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

## Critère de sortie de la Phase 0

La Phase 0 est validée lorsque :

- [ ] MT-P0-01 à MT-P0-06 passent sur la machine Windows de développement.
- [ ] MT-P0-07 confirme les 49 fichiers de l'archive.
- [ ] MT-P0-08 confirme que `main` pointe toujours sur `341929b`.
- [ ] MT-P0-09 ne révèle aucun secret ni artefact de build.
- [ ] MT-P0-10 confirme la CI verte sur les 3 OS, les sanitizers et Miri.
- [ ] Le rapport de revue `code-reviewer` est présent dans `docs/reviews/`.

## À compléter aux phases suivantes

Ces scénarios ne sont **pas** validés à ce jour ; ils seront rédigés avec leurs prérequis, commandes et résultats attendus au moment de la phase correspondante.

| Phase | Scénarios à ajouter |
| --- | --- |
| Phase 1 — Cœur audio, UI, analyse | Latence et xruns par backend (ASIO/CoreAudio/ALSA/JACK), lecture des formats, crossfader et courbes, EQ/filtre, limiteur `-0.3 dBFS`, BPM/tonalité sur corpus, waveforms ≥ 60 FPS |
| Phase 2 — Précision et performance | Key Lock, pitch, scratch, sync tempo/phase, hot cues persistés, loops et beat jump, beatgrid avancée |
| Phase 3 — Bibliothèque et streaming | Import massif SQLite, doublons, ID3, crates et smart playlists, automix, YouTube Music (OAuth, cache, avertissement CGU) |
| Phase 4 — Effets, sampler, stems | Effets par deck et master, sampler 16 pads, séparation Demucs, EQ par stem, mode 4 platines |
| Phase 5 — Matériel | MIDI/HID, MIDI Learn, LED feedback, scripts Lua sandboxés, DVS Serato/Traktor/VirtualDJ |
| Phase 6 — Enregistrement, vidéo, broadcast | WAV/MP3/FLAC et cue, Icecast/Shoutcast, lecture vidéo et karaoké, synchronisation audio/vidéo ±1 frame |
