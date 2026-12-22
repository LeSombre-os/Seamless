# Audit des licences — Seamless V2

- **Date** : 22 décembre 2026
- **Branche / commit** : `V2` — `a1697b9`
- **Périmètre** : `Cargo.toml`, `Cargo.lock` et `cargo metadata --format-version 1 --locked` (toutes cibles et features résolues ; 456 paquets par défaut, 464 avec `--all-features`, voir §7).
- **Licence du projet** : MIT (`Cargo.toml` : `license = "MIT"`, fichier `LICENSE` à la racine).

## 1. Méthode

1. Extraction des métadonnées du graphe verrouillé :
   `cargo metadata --format-version 1 --locked` (et `--no-deps` pour le paquet racine).
2. Regroupement des champs `license`, `license_file` et décompte par expression SPDX.
3. Vérification des cas sensibles : GPL/AGPL/LGPL, MPL, licences composées (`AND`), absence de licence déclarée.
4. Recherche de secrets et de chemins absolus dans les sources (`git grep` sur les fichiers suivis hors `legacy/` et `docs/`).
5. `cargo-deny` et `cargo-about` ne sont pas installés dans l'environnement local : l'audit est fondé sur les métadonnées `cargo metadata` ; le contrôle automatique des licences est délégué à la CI (`.github/workflows/license.yml` et `deny.toml`, voir §7).

Résultat brut : **456 paquets** au total, soit **455 dépendances** hors paquet racine `seamless 0.1.0`, réparties en 33 expressions de licence. Aucun paquet sans licence déclarée, aucun `license_file` seul, aucune licence AGPL.

## 2. Décision du projet

**Seamless V2 est distribué sous licence MIT** (décision explicite, alignée sur `Cargo.toml` et `LICENSE`). Toutes les dépendances utilisées sont compatibles avec une distribution du binaire et des sources du projet sous MIT :

- licences permissives (MIT, Apache-2.0, BSD, ISC, Zlib, Unlicense, BSL-1.0, Unicode-3.0, CDLA-Permissive-2.0, 0BSD, OFL-1.1/Ubuntu-font-1.0 pour les polices embarquées) ;
- MPL-2.0 pour les crates `symphonia` (copyleft faible au niveau fichier, sans contamination du code MIT tant que les fichiers Symphonia ne sont pas modifiés ; les sources des fichiers MPL modifiés restent à rendre disponibles) ;
- aucune licence GPL, AGPL ou LGPL imposée.

### Cas particuliers à choix multiple

| Dépendance | Version | Licence déclarée | Choix retenu | Justification |
| --- | --- | --- | --- | --- |
| `r-efi` (tirée par `getrandom 0.4.4`) | 7.2.0 | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | **MIT OR Apache-2.0** | On écarte l'option LGPL-2.1-or-later ; seules les options permissives sont utilisées. |
| `self_cell` (tirée par `epaint 0.38.0` / `eframe`) | 1.3.0 | `Apache-2.0 OR GPL-2.0-only` | **Apache-2.0** | On écarte l'option GPL-2.0-only ; licence permissive retenue. |

Ces deux versions sont toujours présentes dans `Cargo.lock` à la date de l'audit (vérifié).

## 3. Dépendances directes

Versions résolues dans `Cargo.lock` (les contraintes de `Cargo.toml` peuvent être plus larges, ex. `rand = "0.8.5"` résolu en `0.8.8`).

| Dépendance | Version | Licence | Statut |
| --- | --- | --- | --- |
| `rtrb` | 0.4.1 | MIT OR Apache-2.0 | requise |
| `rustfft` | 6.4.1 | MIT OR Apache-2.0 | requise |
| `cpal` | 0.18.2 | Apache-2.0 | optionnelle (`audio`) |
| `symphonia` | 0.6.1 | MPL-2.0 | optionnelle (`audio`) |
| `signalsmith-stretch` | 0.1.3 | MIT | optionnelle (`audio`) |
| `eframe` | 0.38.0 | MIT OR Apache-2.0 | optionnelle (`ui`) |
| `rusqlite` | 0.44.0 | MIT | optionnelle (`library`) |
| `ureq` | 2.12.1 | MIT OR Apache-2.0 | optionnelle (`library`) |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | optionnelle (`library`, `controllers`) |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 | optionnelle (`library`) |
| `base64` | 0.22.1 | MIT OR Apache-2.0 | optionnelle (`library`) |
| `rand` | 0.8.8 | MIT OR Apache-2.0 | optionnelle (`library`) |
| `aes-gcm` | 0.10.3 | Apache-2.0 OR MIT | optionnelle (`library`) |
| `crypto_secretbox` | 0.1.1 | Apache-2.0 OR MIT | optionnelle (`library`) |
| `mlua` | 0.12.3 | MIT | optionnelle (`controllers`) |
| `hound` | 3.5.1 | Apache-2.0 | optionnelle (`record`) + dev-dependency |
| `flacenc` | 0.5.1 | Apache-2.0 | optionnelle (`record`) |
| `chelys-mp3` | 0.0.4 | MIT | optionnelle (`record`) |

## 4. Dépendances transitives (455 paquets)

Regroupement par expression de licence déclarée dans `cargo metadata`. Les paquets incluent les dépendances spécifiques à toutes les plateformes cibles (Windows, macOS, Linux, Android, WASI, etc.) résolues dans `Cargo.lock` ; un binaire donné n'en embarque qu'un sous-ensemble.

| Licence | Nb | Paquets (nom version) |
| --- | ---: | --- |
| `MIT OR Apache-2.0` | 206 | accesskit 0.25.2, aead 0.5.2, aes 0.8.4, ahash 0.8.17, android-activity 0.6.1, arboard 3.7.0, arrayvec 0.7.9, as-raw-xcb-connection 1.0.1, base64 0.22.1, bitflags 2.13.2, block-buffer 0.10.4, bstr 1.14.0, bumpalo 3.20.4, cc 1.14.0, cfg-if 1.0.5, cipher 0.4.4, core-foundation 0.9.4, core-foundation-sys 0.8.7, core-graphics 0.23.2, core-graphics-types 0.1.3, cpufeatures 0.2.17, crc 3.4.0, crc32fast 1.5.6, crc-catalog 2.5.0, crossbeam-utils 0.8.23, crypto-common 0.1.7, ctr 0.9.2, dasp 0.11.0, dasp_envelope 0.11.0, dasp_frame 0.11.0, dasp_interpolate 0.11.0, dasp_peak 0.11.0, dasp_ring_buffer 0.11.0, dasp_rms 0.11.0, dasp_sample 0.11.0, dasp_signal 0.11.0, dasp_slice 0.11.0, dasp_window 0.11.1, digest 0.10.7, displaydoc 0.2.7, document-features 0.2.12, ecolor 0.38.0, eframe 0.38.0, egui 0.38.0, egui_glow 0.38.0, egui-wgpu 0.38.0, egui-winit 0.38.0, either 1.19.0, emath 0.38.0, epaint 0.38.0, errno 0.3.15, euclid 0.22.14, fdeflate 0.3.7, find-msvc-tools 0.1.18, fixedbitset 0.5.9, flate2 1.1.11, font-types 0.12.7, form_urlencoded 1.2.3, futures-core 0.3.34, futures-task 0.3.34, futures-util 0.3.34, getrandom 0.2.17, getrandom 0.4.4, glob 0.3.4, half 2.7.1, hash32 0.3.1, hashbrown 0.15.5, hashbrown 0.17.2, hashlink 0.12.3, heapless 0.8.0, hermit-abi 0.5.3, idna 1.1.0, image 0.25.10, inout 0.1.4, itertools 0.13.0, itertools 0.15.0, itoa 1.0.19, jni 0.22.4, jni-macros 0.22.4, jni-sys 0.3.1, jni-sys 0.4.1, jni-sys-macros 0.4.1, jobserver 0.1.35, js-sys 0.3.107, lazy_static 1.5.1, libc 0.2.191, litrs 1.1.0, lock_api 0.4.14, log 0.4.35, md-5 0.10.6, memmap2 0.9.12, naga 30.0.2, naga-types 30.0.2, ndk 0.9.0, ndk-context 0.1.1, ndk-sys 0.6.0+11769913, num-complex 0.4.6, num-derive 0.4.2, num-integer 0.1.47, num-traits 0.2.19, once_cell 1.21.4, opaque-debug 0.3.1, parking_lot 0.12.5, parking_lot_core 0.9.12, percent-encoding 2.3.2, petgraph 0.8.3, pkg-config 0.3.34, png 0.18.1, polycool 0.4.0, ppv-lite86 0.2.21, prettyplease 0.2.37, primal-check 0.3.4, proc-macro2 1.0.107, proc-macro-crate 3.5.0, profiling 1.0.18, quote 1.0.47, rand 0.8.8, rand_chacha 0.3.1, rand_core 0.6.4, read-fonts 0.46.0, regex 1.13.2, regex-automata 0.4.19, regex-lite 0.1.9, regex-syntax 0.8.12, renderdoc-sys 1.1.0, rtrb 0.4.1, rustc_version 0.4.1, rustfft 6.4.1, rustls-pki-types 1.16.0, rustversion 1.0.23, salsa20 0.10.2, scopeguard 1.2.0, semver 1.0.28, seq-macro 0.3.6, serde 1.0.230, serde_core 1.0.230, serde_derive 1.0.230, serde_json 1.0.157, sha2 0.10.9, shlex 1.3.0, shlex 2.0.1, simdutf8 0.1.5, skrifa 0.49.0, smallvec 1.16.6, smol_str 0.2.2, stable_deref_trait 1.2.1, static_assertions 1.1.0, strength_reduce 0.2.4, syn 2.0.119, syn 3.0.10, thiserror 1.0.69, thiserror 2.0.21, thiserror-impl 1.0.69, thiserror-impl 2.0.21, toml_datetime 1.1.3+spec-1.1.0, toml_edit 0.25.21+spec-1.1.0, toml_parser 1.1.7+spec-1.1.0, transpose 0.2.3, typenum 1.20.1, unicode-segmentation 1.14.0, unicode-width 0.2.3, universal-hash 0.5.1, ureq 2.12.1, url 2.5.9, wasm-bindgen 0.2.130, wasm-bindgen-futures 0.4.80, wasm-bindgen-macro 0.2.130, wasm-bindgen-macro-support 0.2.130, wasm-bindgen-shared 0.2.130, web-sys 0.3.107, web-time 1.1.0, weezl 0.1.12, wgpu 30.0.2, wgpu-core 30.0.2, wgpu-core-deps-windows-linux-android 30.0.2, wgpu-hal 30.0.2, wgpu-naga-bridge 30.0.2, wgpu-types 30.0.2, windows 0.62.2, windows_aarch64_gnullvm 0.52.6, windows_aarch64_msvc 0.52.6, windows_i686_gnu 0.52.6, windows_i686_gnullvm 0.52.6, windows_i686_msvc 0.52.6, windows_x86_64_gnu 0.52.6, windows_x86_64_gnullvm 0.52.6, windows_x86_64_msvc 0.52.6, windows-collections 0.3.2, windows-core 0.62.2, windows-future 0.3.2, windows-implement 0.60.2, windows-interface 0.59.3, windows-link 0.101.0, windows-link 0.2.1, windows-numerics 0.3.1, windows-result 0.4.1, windows-strings 0.5.1, windows-sys 0.101.0, windows-sys 0.52.0, windows-sys 0.59.0, windows-sys 0.61.2, windows-targets 0.52.6, windows-threading 0.2.1, wl-clipboard-rs 0.9.5, x11rb 0.13.2, x11rb-protocol 0.13.2 |
| `MIT` | 83 | alsa-sys 0.4.0, android-properties 0.2.2, block2 0.5.1, block2 0.6.2, built 0.7.7, bytes 1.12.2, calloop 0.13.0, calloop-wayland-source 0.3.0, cfg_aliases 0.2.2, chelys-core 0.0.4, chelys-mp3 0.0.4, combine 4.6.10, crunchy 0.2.4, dispatch 0.2.0, dlib 0.5.3, extended 0.1.0, fax 0.2.7, generic-array 0.14.7, glutin-winit 0.5.0, harfrust 0.15.0, libm 0.2.16, libredox 0.1.25, libsqlite3-sys 0.41.0, luajit-src 210.7.5+63c8f1a, lua-src 551.1.1, mlua 0.12.3, mlua-sys 0.14.0, nom 7.1.3, nom 8.0.0, objc2 0.5.3, objc2 0.6.5, objc2-app-kit 0.2.2, objc2-cloud-kit 0.2.2, objc2-contacts 0.2.2, objc2-core-data 0.2.2, objc2-core-image 0.2.2, objc2-core-location 0.2.2, objc2-encode 4.1.0, objc2-foundation 0.2.2, objc2-foundation 0.3.2, objc2-link-presentation 0.2.2, objc2-metal 0.2.2, objc2-quartz-core 0.2.2, objc2-symbols 0.2.2, objc2-ui-kit 0.2.2, objc2-uniform-type-identifiers 0.2.2, objc2-user-notifications 0.2.2, objc-sys 0.3.5, orbclient 0.3.55, os_pipe 1.2.4, quick-xml 0.41.0, redox_syscall 0.4.1, redox_syscall 0.5.18, redox_syscall 0.9.5, rsqlite-vfs 0.2.0, rusqlite 0.44.0, signalsmith-stretch 0.1.3, simd-adler32 0.3.10, slab 0.4.12, smithay-client-toolkit 0.19.2, sqlite-wasm-rs 0.7.1, synstructure 0.14.0, tiff 0.11.3, tokio 1.54.2, tracing 0.1.45, tracing-core 0.1.37, tree_magic_mini 3.2.2, wayland-backend 0.3.17, wayland-client 0.31.15, wayland-csd-frame 0.3.0, wayland-cursor 0.31.14, wayland-protocols 0.32.13, wayland-protocols-plasma 0.3.12, wayland-protocols-wlr 0.3.12, wayland-scanner 0.31.11, wayland-sys 0.31.11, which 8.0.7, winnow 1.0.5, x11-dl 2.21.0, xcursor 0.3.12, xkbcommon-dl 0.4.2, xml-rs 0.8.29, zmij 1.0.23 |
| `Apache-2.0 OR MIT` | 35 | aes-gcm 0.10.3, atomic-waker 1.1.2, autocfg 1.5.2, bit-set 0.10.0, bit-vec 0.9.1, color 0.3.3, concurrent-queue 2.5.0, crypto_secretbox 0.1.1, equivalent 1.0.3, fearless_simd 1.3.0, fearless_simd_macros 0.1.0, ghash 0.5.1, glifo 0.5.0, idna_adapter 1.2.2, indexmap 2.15.0, kurbo 0.13.1, linebender_resource_handle 0.1.1, nohash-hasher 0.2.0, peniko 0.6.1, pin-project 1.2.0, pin-project-internal 1.2.0, pin-project-lite 0.2.19, polling 3.12.0, poly1305 0.8.0, polyval 0.6.2, portable-atomic 1.15.0, portable-atomic-util 0.2.8, rustc-hash 2.1.4, simd_cesu8 1.2.1, utf_types 1.0.0, utf8_iter 1.1.0, uuid 1.29.3, vello_common 0.4.0, vello_cpu 0.4.0, zeroize 1.9.2 |
| `Unicode-3.0` | 18 | icu_collections 2.4.0, icu_locale_core 2.4.0, icu_normalizer 2.4.0, icu_normalizer_data 2.4.0, icu_properties 2.4.0, icu_properties_data 2.4.0, icu_provider 2.4.0, litemap 0.8.3, potential_utf 0.1.6, tinystr 0.8.5, writeable 0.6.4, yoke 0.8.4, yoke-derive 0.8.4, zerofrom 0.1.8, zerofrom-derive 0.1.8, zerotrie 0.2.5, zerovec 0.11.9, zerovec-derive 0.11.7 |
| `MIT/Apache-2.0` | 17 | bitflags 1.3.2, coreaudio-rs 0.14.2, downcast-rs 1.2.1, fallible-iterator 0.3.0, fallible-streaming-iterator 0.1.9, foreign-types 0.5.0, foreign-types-macros 0.2.4, foreign-types-shared 0.3.1, guillotiere 0.7.0, minimal-lexical 0.2.1, plain 0.2.3, quick-error 2.0.1, scoped-tls 1.0.1, send_wrapper 0.6.0, type-map 0.5.1, vcpkg 0.2.15, version_check 0.9.5 |
| `MPL-2.0` | 16 | symphonia 0.6.1, symphonia-bundle-flac 0.6.1, symphonia-bundle-mp3 0.6.1, symphonia-codec-aac 0.6.1, symphonia-codec-adpcm 0.6.1, symphonia-codec-alac 0.6.1, symphonia-codec-pcm 0.6.1, symphonia-codec-vorbis 0.6.1, symphonia-common 0.6.1, symphonia-core 0.6.1, symphonia-format-caf 0.6.1, symphonia-format-isomp4 0.6.1, symphonia-format-mkv 0.6.1, symphonia-format-ogg 0.6.1, symphonia-format-riff 0.6.1, symphonia-metadata 0.6.1 |
| `Apache-2.0` | 14 | clang-sys 1.9.1, codespan-reporting 0.13.1, cpal 0.18.2, flacenc 0.5.1, gethostname 1.1.0, gl_generator 0.14.0, glutin 0.32.3, glutin_egl_sys 0.7.1, glutin_glx_sys 0.6.1, glutin_wgl_sys 0.6.1, hound 3.5.1, khronos_api 3.1.0, unicode-general-category 1.1.0, winit 0.30.13 |
| `Zlib OR Apache-2.0 OR MIT` | 12 | bytemuck 1.25.2, bytemuck_derive 1.12.1, dispatch2 0.3.1, objc2-app-kit 0.3.2, objc2-audio-toolbox 0.3.2, objc2-avf-audio 0.3.2, objc2-core-audio 0.3.2, objc2-core-audio-types 0.3.2, objc2-core-foundation 0.3.2, objc2-core-graphics 0.3.2, objc2-io-surface 0.3.2, objc2-ui-kit 0.3.2 |
| `MIT OR Apache-2.0 OR Zlib` | 6 | cursor-icon 1.2.0, glow 0.17.0, raw-window-handle 0.6.2, xkeysym 0.2.1, zune-core 0.5.4, zune-jpeg 0.5.15 |
| `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | 5 | linux-raw-sys 0.12.1, linux-raw-sys 0.4.15, rustix 0.38.44, rustix 1.1.6, wasi 0.11.1+wasi-snapshot-preview1 |
| `Unlicense OR MIT` | 5 | aho-corasick 1.1.5, byteorder 1.5.1, byteorder-lite 0.1.0, memchr 2.8.4, winapi-util 0.1.11 |
| `Zlib` | 4 | foldhash 0.1.5, foldhash 0.2.0, slotmap 1.1.1, zlib-rs 0.6.9 |
| `Apache-2.0/MIT` | 3 | alsa 0.11.0, cexpr 0.6.0, rustc-hash 1.1.0 |
| `ISC` | 3 | libloading 0.8.9, rustls-webpki 0.103.17, untrusted 0.9.0 |
| `(MIT OR Apache-2.0) AND Unicode-3.0` | 2 | unicode-ident 1.0.27, unicode-properties 0.1.5 |
| `BSD-2-Clause OR Apache-2.0 OR MIT` | 2 | zerocopy 0.8.66, zerocopy-derive 0.8.66 |
| `BSD-3-Clause` | 2 | bindgen 0.70.1, subtle 2.6.1 |
| `BSD-3-Clause OR Apache-2.0` | 2 | moxcms 0.8.2, pxfm 0.2.2 |
| `BSD-3-Clause OR MIT OR Apache-2.0` | 2 | num_enum 0.7.6, num_enum_derive 0.7.6 |
| `BSL-1.0` | 2 | clipboard-win 5.5.0, error-code 3.4.0 |
| `CDLA-Permissive-2.0` | 2 | webpki-roots 0.26.11, webpki-roots 1.0.12 |
| `MIT OR Zlib OR Apache-2.0` | 2 | miniz_oxide 0.8.9, miniz_oxide 0.9.1 |
| `Unlicense/MIT` | 2 | same-file 1.0.6, walkdir 2.5.1 |
| `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` | 1 | epaint_default_fonts 0.38.0 |
| `0BSD OR MIT OR Apache-2.0` | 1 | adler2 2.0.1 |
| `Apache-2.0 AND ISC` | 1 | ring 0.17.14 |
| `Apache-2.0 AND MIT` | 1 | dpi 0.1.2 |
| `Apache-2.0 OR GPL-2.0-only` | 1 | self_cell 1.3.0 |
| `Apache-2.0 OR ISC OR MIT` | 1 | rustls 0.23.49 |
| `BSD-2-Clause OR MIT OR Apache-2.0` | 1 | mach2 0.6.0 |
| `MIT / Apache-2.0` | 1 | cgl 0.3.2 |
| `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | 1 | r-efi 7.2.0 |
| `Zlib OR MIT OR Apache-2.0` | 1 | maybe-dangling 0.1.2 |

## 5. Constat sur les licences faibles ou fortes

- **GPL / AGPL fortes** : aucune imposée. Seule occurrence d'une option GPL : `self_cell 1.3.0` (`Apache-2.0 OR GPL-2.0-only`), avec choix explicite **Apache-2.0**.
- **LGPL** : aucune imposée. Seule occurrence d'une option LGPL : `r-efi 7.2.0` (`MIT OR Apache-2.0 OR LGPL-2.1-or-later`), avec choix explicite **MIT OR Apache-2.0**.
- **MPL-2.0 (copyleft faible au niveau fichier)** : 16 crates `symphonia` (dépendance directe optionnelle, feature `audio`). Aucune contamination du code MIT ; obligation de fournir les sources des fichiers MPL-2.0 modifiés si le projet les modifie. Accepté.
- **Licences de polices** : `epaint_default_fonts 0.38.0` est sous `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`. Ses notices de licence doivent accompagner toute distribution du binaire embarquant les polices par défaut d'`eframe`.
- **Licences permissives** : toutes les autres expressions sont permissives ou à choix permissif (MIT, Apache-2.0, BSD, ISC, Zlib, BSL-1.0, Unlicense, Unicode-3.0, CDLA-Permissive-2.0, 0BSD, LLVM-exception). Pour les expressions `OR`, le choix permissif s'applique ; pour les `AND` (`ring`, `dpi`, `unicode-ident`, `unicode-properties`, `epaint_default_fonts`), toutes les composantes sont permissives (hors obligations de notices).
- **Licences manquantes** : aucune dépendance sans `license` déclarée ; aucune dépendance avec uniquement `license_file`.

## 6. Secrets et chemins absolus

Recherche en lecture seule sur les fichiers suivis (`git grep`, hors `legacy/` et `docs/`) :

- Motifs de secrets testés : clés AWS (`AKIA...`), jetons GitHub (`ghp_`, `github_pat_`), clés OpenAI/Stripe (`sk-...`), jetons Slack (`xox[baprs]-`), clés Google (`AIza...`), clés privées PEM (`-----BEGIN ... PRIVATE KEY-----`), fichiers `.env`, `.pem`, `.key`, `.p12`, `id_rsa`, `credential`.
- **Aucun secret ni fichier de clé trouvé.** Les occurrences de `password`, `client_secret`, `access_token`, `refresh_token` dans `src/` sont des champs, paramètres ou fixtures de test factices (`acc`, `ref`, `secret-1`, `access-secret`, `jeton`).
- Chemins absolus : **aucun** dans `src/`, `tests/` ni les fichiers de configuration. Les seules occurrences sont dans `legacy/v1.2.1/docs/INSTALLATION.md` (exemples destinés à l'utilisateur, hors code V2).

## 7. Automatisation en CI (cargo-deny)

- **Workflow** : `.github/workflows/license.yml`, déclenché sur `push` et `pull_request`, permissions `contents: read`, sans secret.
- **Outil** : `EmbarkStudios/cargo-deny-action@v2` (cargo-deny 0.22.x), configuration `deny.toml`, commande `check licenses bans sources advisories`, options `--all-features --locked`, Rust stable.
- **Licences** : liste blanche de `deny.toml` alignée sur cet audit (15 identifiants SPDX). Toute licence hors liste fait échouer la CI. `r-efi` (`MIT OR Apache-2.0 OR LGPL-2.1-or-later`) et `self_cell` (`Apache-2.0 OR GPL-2.0-only`) passent par les branches MIT/Apache-2.0 autorisées, sans exception GPL/LGPL. `MPL-2.0` (symphonia), `OFL-1.1` et `Ubuntu-font-1.0` (polices d'`epaint_default_fonts`) sont acceptées explicitement et justifiées en commentaire dans `deny.toml`.
- **Périmètre** : `all-features = true`, toutes cibles résolues. Avec `--all-features`, `cargo metadata --locked` compte **464 paquets** (les 456 par défaut + 8 paquets des features `jack`/`asio` : `asio-sys 0.4.0`, `jack 0.13.5`, `jack-sys 0.5.1`, `bindgen 0.72.1`, `libloading 0.7.4`, `winapi 0.3.9`, `winapi-x86_64-pc-windows-gnu 0.4.0`, `winapi-i686-pc-windows-gnu 0.4.0`), tous couverts par la liste blanche (Apache-2.0, MIT, MIT/Apache-2.0, ISC, BSD-3-Clause). Aucun crate GPL/LGPL n'est imposé, y compris avec `jack`/`asio`.
- **Autres contrôles** : `bans` (versions multiples en avertissement, wildcards refusés), `sources` (crates.io uniquement, aucune source git), `advisories` (base RustSec récupérée sur le réseau ; vulnérabilités bloquantes sur tout le graphe, `unmaintained`/`unsound` limités aux dépendances directes par défaut, `yanked` en avertissement).
- **cargo-about** : non activé dans cette étape. La génération des notices (MIT/Apache-2.0/MPL-2.0/OFL-1.1) exige une configuration et un template de notices qui n'ont pas pu être validés localement ; aucune archive de notices (JAR ou autre) n'est produite par la CI. La génération reste à faire avant distribution, car les obligations MIT, MPL-2.0 et OFL/Ubuntu-font subsistent.
- **Validation locale** : l'action GitHub et `cargo-deny` ne sont pas disponibles localement. Seuls `cargo metadata --locked`, la syntaxe TOML/YAML et la couverture de la liste blanche ont été vérifiés ici ; la validation complète du workflow est à confirmer au premier passage de la CI après push.

## 8. Limites de l'audit

- `cargo-deny` et `cargo-about` ne sont pas installés localement : la vérification CI existe (`.github/workflows/license.yml`) mais n'a pas pu être exécutée ici ; pas de génération d'attributions en CI (voir §7).
- Le job `advisories` dépend du réseau (clone de la base RustSec) et peut échouer si une nouvelle alerte est publiée sans changement de code ; à la date de l'audit, `unmaintained`/`unsound` transitifs (ex. `heapless 0.8.0`, `ring 0.17.14`, `xml-rs 0.8.29`) sont hors portée bloquante par défaut.
- Les licences sont celles déclarées dans les manifestes des crates ; les textes de licence joints aux crates n'ont pas été relus un par un.
- L'instantané couvre toutes les cibles et features résolues dans `Cargo.lock` (455 dépendances en features par défaut, 463 avec `--all-features`, versions spécifiques aux OS et doublons de versions compris) ; chaque binaire n'embarque qu'un sous-ensemble.
- À refaire avant distribution (génération d'un fichier de notices via `cargo-about` pour MIT/Apache-2.0/MPL-2.0/OFL-1.1) et après tout changement de `Cargo.lock` ; la CI `cargo-deny` alerte déjà sur les licences, mais cet audit n'est pas un avis juridique.
