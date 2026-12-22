# Revue avant push — Phase 7 finale (bêta club, UI, vidéo, licences)

- **Date** : 2026-12-22
- **Branche** : `V2`
- **Base** : `a1697b9` (dettes locales phases 2 à 6)

## Changements relus

- **Phase 7 bêta club** : `src/diagnostics.rs` (`AudioSnapshot::capture`, `DiagnosticsMonitor`, journal circulaire préalloué), atomiques moteur `buffer_frames` et `sampler_active_pads`, `tests/diagnostics.rs`, panneau Diagnostics dans l'UI, `docs/phase-7-todo.md`, `docs/packaging.md`, scripts `scripts/build-release.ps1` et `scripts/build-release.sh` (archive + SHA-256, sans signature).
- **Décodage vidéo réel** : abstraction `VideoDecoder`, `FfmpegDecoder` (binaires ffmpeg/ffprobe externes, sans shell), `VideoSync`/`SynchronizedVideo`, `tests/video_decode.rs`, ADR-020, boutons « Décoder image A/B » dans `src/ui/phase6.rs`.
- **Import bibliothèque en arrière-plan** : `src/library/background.rs` (thread dédié, connexion SQLite propre, lots de 32, progression/erreurs), WAL + `busy_timeout`, câblage UI bouton Importer et glisser-déposer, tests worker dans `tests/library.rs`.
- **Licences** : `docs/licences.md` (456 paquets par défaut, 464 avec `--all-features`, aucune GPL/LGPL imposée, MPL-2.0 Symphonia et polices OFL documentées), `deny.toml`, `.github/workflows/license.yml` (job « Licences »), ADR-021.
- **Refonte visuelle** : `src/ui/theme.rs` (palette Encre/Ambre/Cyan, cartes, pastilles, boutons hiérarchisés, VU-mètres segmentés, contrastes WCAG testés), rail de transport, vue en cartes, ScrollArea global, section Racks, panneau Diagnostics ; thème appliqué à `phase6.rs` et `waveform.rs`. IDs egui, actions DeckAction et interactions conservés.
- **Correctifs Phase 6** : création synchrone du sink et de l'encodeur MP3, erreurs immédiates testées, `Drop` désactive les prises master, FLAC encodé par blocs (`FlacWriter`) sans accumulation mémoire, tests `tests/phase6.rs` étendus.
- **Docs** : roadmap Phase 7, MT-P7-01 à 03 dans `docs/manual-tests.md`, ARCHITECTURE, phase-6-todo, phase-2/4 todo (audit licences, tests sync/redémarrage/UI bibliothèque), revue.

## Vérifications exécutées

- `cargo fmt --all -- --check` : OK.
- `cargo clippy --locked --all-targets --features audio,ui -- -D warnings` : OK, aucun avertissement.
- `cargo test --locked --all-targets` : **259 tests, 0 échec** (lib 210 dont thème/diagnostics, 4 controller_phase5, 9 decode, 3 diagnostics, 2 hot_cues, 7 library, 7 no_alloc, 10 phase6, 1 smoke, 2 sync_latency, 4 video_decode avec ffmpeg local).
- `cargo test --locked --no-default-features` : OK.
- `cargo test --locked --doc` : OK.
- `cargo build --locked --release` : OK.
- Lancement de `target/release/seamless.exe` : processus vivant après 6 s, arrêt propre forcé ; interaction visuelle non testée.
- `cargo-deny` et l'action GitHub Licences ne sont pas exécutables localement ; premier passage à vérifier après push.

## Règles absolues SPEC §2

1. Branche `V2` uniquement, `main` intacte : respecté.
2. Aucun secret, chemin absolu codé en dur ni binaire lourd : respecté (audit `docs/licences.md`).
3. Callback audio sans allocation/désallocation/lock/log/I/O : atomiques et diagnostics hors callback, `tests/no_alloc.rs` vert.
4. Limiteur brickwall master toujours dernier : inchangé.
5. Dépendances MIT/Apache/MPL compatibles documentées : ADR-020 (ffmpeg externe), ADR-021 (cargo-deny), `deny.toml`.
6. Documentation publique (Rustdoc) : nouvelles API documentées.
7. Tests unitaires + intégration + scénarios manuels : ajoutés (diagnostics, vidéo, bibliothèque, Phase 7).
8. UI hors callback, pas de réseau au démarrage : respecté.
9. SQLite/import hors callback : worker dédié.
10. Aucune GPL imposée : audit licences et CI.
11. `legacy/v1.2.1/` intact : inchangé.
12. CI verte avant push effectif : à vérifier après push (jobs Tests/Format/Coverage/Miri/Sanitizers + Licences).

## Limites et validations réelles restant `[ ]`

- Diagnostics : mesure réelle 10 min/30 min, latence pilote non incluse, latence réelle < 10 ms et 60 FPS à mesurer.
- Packaging : exécution des scripts et test des archives sur machines vierges Windows/macOS/Linux, signatures Authenticode/codesign/notarytool/GPG, CI de release et paquets Linux non faits.
- Vidéo : rendu GPU réel OpenGL/Vulkan/DirectX, synchronisation visible ±1 frame et sortie plein écran multi-écran restent à valider ; ffmpeg externe non distribué.
- Import bibliothèque : pas d'annulation, progression textuelle ; analyse BPM toujours au chargement deck.
- Audit licences : `cargo-about`/notices non générés, premier passage cargo-deny en CI à confirmer.
- Rendu visuel réel de la refonte (cartes, VU-mètres, responsive, focus clavier) non inspecté à l'écran.

## Conclusion

Lot Phase 7, vidéo, licences et refonte UI cohérent et testé localement ; validations matérielles/OS/signature et rendu visuel restent explicitement `[ ]`. Prêt pour commit, push et vérification CI (9 jobs).