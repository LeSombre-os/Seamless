# Packaging et distribution — Seamless V2

- **Date** : 2026-12-22
- **Branche** : `V2`
- **Statut** : documentation et scripts locaux prêts ; builds physiques réels,
  signatures et notarisation **non exécutés** (`[ ]`).

## 1. Règles

- Aucun secret, certificat, clé privée ou profil de notarisation dans le
  dépôt ; ils vivent sur la machine de release ou dans les secrets CI.
- Aucun chemin absolu dans les scripts : tout est relatif à la racine du dépôt
  (`scripts/build-release.*` remonte d'un dossier).
- Les scripts produisent une archive **non signée** dans `target/dist/`
  (ignoré par git via `/target/`) et n'effectuent aucune publication.
- Un working tree sale est refusé par défaut (`-AllowDirty` /
  `--allow-dirty` pour un essai local uniquement).
- Version lue depuis `Cargo.toml` (`version = "..."`).
- Seules les features par défaut (`app` = `audio`, `ui`, `controllers`,
  `phase6`) sont compilées. ASIO (`--features asio`, SDK Steinberg requis) et
  JACK (`--features jack`) restent des validations manuelles.

## 2. Prérequis par OS

### Tous

- Rust stable (voir `rust-toolchain.toml`), composants `rustfmt` et `clippy`.
- `--locked` est utilisé partout : `Cargo.lock` fait foi.

### Windows

- Outils de build MSVC (Visual Studio Build Tools, cible
  `x86_64-pc-windows-msvc`).
- `LIBCLANG_PATH` pointant vers le dossier contenant `libclang.dll` (requis
  par `bindgen` pour compiler `signalsmith-stretch`). C'est un chemin de la
  machine de build, à définir dans l'environnement, jamais dans le dépôt.
- `CPAL_ASIO_DIR` uniquement pour `--features asio` (SDK Steinberg, ADR-003).

```powershell
$env:LIBCLANG_PATH = "<dossier contenant libclang.dll>"
bash scripts/build-release.sh --allow-dirty --skip-tests   # ou PowerShell ci-dessous
```

### macOS

- Xcode Command Line Tools (`clang`, `codesign`, `xcrun`, `lipo`).
- Build natif : `scripts/build-release.sh` (cible hôte).
- Build universel : ajouter les deux cibles puis compiler chaque architecture
  et fusionner avec `lipo` (non automatisé par le script actuel) :

```bash
rustup target add x86_64-apple-darwin aarch64-apple-darwin
cargo build --locked --release --target x86_64-apple-darwin
cargo build --locked --release --target aarch64-apple-darwin
lipo -create -output target/dist/seamless-universal \
  target/x86_64-apple-darwin/release/seamless \
  target/aarch64-apple-darwin/release/seamless
```

### Linux

Dépendances système (miroir de la CI) :

```bash
sudo apt-get update
sudo apt-get install -y clang libclang-dev libasound2-dev libxkbcommon-dev \
  libwayland-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev \
  libgl1-mesa-dev libegl1-mesa-dev libfontconfig1-dev
```

## 3. Vérifications avant release

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets --features audio,ui -- -D warnings
cargo test --locked --all-targets
cargo build --locked --release
```

Les scripts exécutent ces trois vérifications (sauf `--skip-tests`) puis
`cargo build --locked --release`.

## 4. Scripts de build

### `scripts/build-release.ps1` (Windows)

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-release.ps1
powershell -ExecutionPolicy Bypass -File scripts/build-release.ps1 -AllowDirty -SkipTests
powershell -ExecutionPolicy Bypass -File scripts/build-release.ps1 -OutputDirectory target/dist
```

Produit `target/dist/seamless-<version>-windows-<arch>.zip` contenant
`seamless.exe`, `README.md` et `LICENSE`, puis affiche le SHA-256.

### `scripts/build-release.sh` (Linux/macOS/Git Bash)

```bash
bash scripts/build-release.sh
bash scripts/build-release.sh --allow-dirty --skip-tests
bash scripts/build-release.sh --output target/dist
```

Produit `target/dist/seamless-<version>-<os>-<arch>.tar.gz` avec le binaire,
`README.md` et `LICENSE`, puis affiche le SHA-256 (`sha256sum` ou `shasum`).

### Ce que les scripts ne font pas

- Pas de signature Authenticode, `codesign`, notarisation, `stapler`, GPG ni
  génération de `.deb`/`.dmg`/`.msi`/AppImage.
- Pas de build croisé ni de build universel macOS.
- Pas de commit, tag, push, upload ou création de release GitHub.
- Pas de test d'installation sur machine vierge (à faire manuellement).

## 5. Variables d'environnement

| Variable | Usage | Lue par les scripts |
|----------|-------|---------------------|
| `LIBCLANG_PATH` | Dossier de `libclang` pour `bindgen` (`signalsmith-stretch`) | Non (héritée de l'environnement par cargo) |
| `CPAL_ASIO_DIR` | SDK Steinberg pour `--features asio` (ADR-003) | Non |
| `CARGO_TARGET_DIR` | Redirige `target/` si souhaité | Non (les chemins d'archive supposent `target/`) |
| `WINDOWS_CERT_THUMBPRINT` | Empreinte SHA-1 du certificat Authenticode | Non — réservée à un futur pipeline de signature |
| `APPLE_SIGNING_IDENTITY` | Identité `Developer ID Application` | Non — réservée |
| `APPLE_NOTARY_PROFILE` | Profil `notarytool` stocké dans le trousseau | Non — réservée |

## 6. Où signer

### Windows — Authenticode

Prérequis : certificat de signature de code OV/EV ou Azure Trusted Signing,
livré hors dépôt. Commande type sur le binaire extrait de l'archive :

```powershell
signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 `
  /sha1 $env:WINDOWS_CERT_THUMBPRINT target\release\seamless.exe
signtool verify /pa /v target\release\seamless.exe
```

Signer **après** le build, puis reconstruire l'archive et son SHA-256. Ne jamais
committer le `.pfx`, son mot de passe ni l'empreinte.

### macOS — codesign + notarisation

Prérequis : compte Apple Developer payant, certificat `Developer ID
Application` dans le trousseau, profil `notarytool` créé avec un mot de passe
d'application (ou clé API) stocké dans le trousseau/CI.

```bash
codesign --force --options runtime --timestamp \
  --sign "$APPLE_SIGNING_IDENTITY" target/dist/seamless
codesign --verify --deep --strict --verbose=2 target/dist/seamless
# Pour un bundle .app (non produit par les scripts actuels) :
# ditto -c -k --keepParent Seamless.app Seamless.zip
xcrun notarytool submit Seamless.zip --keychain-profile "$APPLE_NOTARY_PROFILE" --wait
xcrun stapler staple Seamless.zip   # ou Seamless.app
spctl --assess --type execute --verbose target/dist/seamless
```

Le binaire est un exécutable CLI/GUI sans bundle `.app` pour l'instant : la
notarisation d'un binaire nu peut nécessiter un zip/`.app` selon les outils
Apple ; ce point reste à valider sur macOS réel.

### Linux — optionnel

- `sha256sum` publié avec l'archive (déjà affiché par le script).
- Signature GPG détachée possible : `gpg --armor --detach-sign <archive>`,
  clé publique publiée séparément.
- Paquets `.deb`, AppImage ou Flatpak : non produits, à décider.

## 7. Notes de distribution

- Licence MIT (voir `LICENSE`), notices dépendances : `docs/licences.md`.
- Aucune télémétrie réseau : la télémétrie Phase 7 est **locale** au processus
  (`src/diagnostics.rs`) et n'est pas encore persistée sur disque.
- ASIO n'est pas embarqué dans le build par défaut ; les modèles ONNX ne sont
  pas inclus dans l'archive.
- L'archive ne contient que le binaire, `README.md` et `LICENSE` ; ajouter
  `docs/packaging.md` ou une notice utilisateur si la distribution l'exige.
- Tester chaque archive sur une machine vierge de tout environnement Rust
  (lancement, sortie audio, absence de DLL manquante type WebView2/OpenGL).

## 8. Checklist release `[ ]`

- [ ] Working tree propre et CI verte sur le commit de release.
- [ ] Version `Cargo.toml` / tag cohérents.
- [ ] `cargo fmt`, `clippy`, `tests` verts sur les trois OS.
- [ ] Build physique Windows x64, lancement et sortie audio vérifiés.
- [ ] Build physique macOS (Intel + Apple Silicon ou universel), lancement et
      sortie audio vérifiés.
- [ ] Build physique Linux x86_64, lancement et sortie audio vérifiés.
- [ ] Signature Authenticode Windows + vérification `signtool verify`.
- [ ] `codesign` + notarisation + `stapler` + `spctl` macOS validés.
- [ ] SHA-256 publié à côté de chaque archive.
- [ ] Installation testée sur machine vierge (sans Rust).
- [ ] Checklist matérielle club (`docs/phase-7-todo.md`) exécutée sur la
      machine cible.
