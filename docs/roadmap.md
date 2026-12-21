# Roadmap — Seamless V2

Ordre strictement bloquant. Chaque phase se termine par : tests verts → CI verte → push sur `V2` → validation utilisateur. Aucune phase suivante sans tous les critères cochés.

## Phase 0 — Fondations projet et dépôt GitHub

**Statut : validée techniquement — en attente de validation utilisateur**

- [x] Audit du dépôt existant (`docs/AUDIT-DEPOT.md`)
- [x] Stratégie de dépôt appliquée : branche `V2`, archive `legacy/v1.2.1/`, `main` intacte (`docs/ADR-001-strategie-depot.md`)
- [x] ADR stack Rust (`docs/ADR-000-stack.md`)
- [x] Squelette Rust compilant (`Cargo.toml`, `src/lib.rs`, `src/main.rs`, `tests/smoke.rs`)
- [x] `rustfmt`, `clippy`, presets sanitizers, Miri
- [x] `.github/workflows/ci.yml` : build, tests, sanitizers, format sur `push` et `pull_request`
- [x] `.gitignore` et `.gitattributes` (LFS pour les modèles)
- [x] CI verte sur le commit poussé (3 OS)
- [x] `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release` OK
- [x] Revue `code-reviewer` avant push (`docs/reviews/`) et corrections vérifiées

**Critères d'acceptation**
- [x] CI passe sur le commit poussé (Ubuntu, macOS, Windows).
- [x] Build local + tests + format OK.
- [x] Aucun secret, aucun binaire de build commité.

> **UBSan** : non exposé par `rustc` ; remplacé par Miri et les contrôles d'overflow (`ADR-002`).

## Phase 1 — Cœur audio + UI minimale + analyse BPM/Key

**Statut : implémentée, poussée et CI verte ; validation matérielle en attente**

Les scénarios matériels restant à exécuter sont consignés dans [`manual-tests.md`](manual-tests.md#reportés--validations-matérielles-de-la-phase-1) ; la Phase 2 démarre sur décision utilisateur du 2026-12-15 sans attendre ces validations.

- [x] Backends `cpal` : WASAPI, CoreAudio, ALSA ; ASIO et JACK optionnels. ASIO requiert le SDK Steinberg et reste à valider sur matériel.
- [x] Deux streams Master + Cue, callback lock-free, ring buffers `rtrb`; la taille de buffer est celle du périphérique, le choix 64/128/256 reste à exposer.
- [x] Deck : Play/Pause/Stop, décodage MP3/WAV/FLAC/AIFF/OGG/AAC/M4A, cue au début. Seek, boucle et pitch sont des placeholders.
- [x] Mixage : EQ 3 bandes full kill, filtre bipolaire, crossfader A/B/Thru (Smooth/Scratch/Dip), limiteur brickwall, vu-mètres.
- [x] Analyse offline : BPM, tonalité chromagramme + Krumhansl-Schmuckler (Camelot), beatgrid initiale sur la durée (édition, décalage et gestion ½/×2 reportés en Phase 2), énergie, forme d'onde low/mid/high.
- [x] UI minimale : 2 platines, crossfader, EQ, filtre, pitch, Play/Cue, waveform OpenGL via egui/Glow, mode sombre, FPS/xruns.
- [x] Tests locaux : 74 tests verts avec `app` (67 lib + 7 intégration), 41 sans features par défaut, zéro allocation et zéro désallocation sur 1000 rendus, clippy et fmt verts.
- [ ] Latence < 10 ms mesurée sur matériel réel.
- [ ] Zéro xrun sur 10 minutes.
- [ ] Corpus réel de 10 morceaux : BPM ≥ 95 %, tonalité ≥ 80 %.
- [ ] Waveforms à 60 FPS sur 5 minutes.
- [x] Coverage ≥ 60 % sur `audio/` et `analysis/` : mesure locale `audio/backend` 60,57 %, `audio/decode` 63,11 %, `audio/engine` 93,12 % (agrégat `audio/` ≈ 73,4 %), `analysis/` > 95 %. Job CI `Coverage` ajouté (seuil global testable 60 %).
- [x] CI verte sur le commit poussé (3 OS) : run `49640231246`, 8/8 jobs verts sur `b8b9467` (Format, 3 OS, Coverage, ASan, TSan, Miri ciblé).

**Critères d'acceptation** : limiteur ≤ -0,3 dBFS (test automatisé), zéro allocation callback (test automatisé), CI verte, puis validation matérielle des points ci-dessus.

## Phase 2 — Précision, time-stretch et performance

**Statut : en cours - time-stretch/Key Lock, brake/start, beatgrid éditable, hot cues persistés (fichier config)/Beat Jump, loops, Loop Roll, Slip, Slicer et sync partielle, non validés matériellement**

- [x] Time-stretch/Key Lock via Signalsmith Stretch (MIT, remplace RubberBand GPL ; voir `docs/ADR-009-signalsmith-stretch.md`), pitch ±12 demi-tons, scratch cubique partiel (historique 3 s, offset positif borné, seek de reprise fiabilisé par handshake générationnel décodeur/worker et pré-roll STFT de 0,15 s après reset).
- [x] Brake/start configurable : durées 50–2000 ms, rampe de vitesse dans le worker (ring de sortie réduit à 8 192 échantillons), sliders UI et bouton Stop avec freinage — validé par tests unitaires, pas encore à l'écoute matérielle.
- [x] Sync tempo + phase entre deux decks (correcteur PI côté UI, sélection du master auto/A/B UI et état maître/BPM côté moteur via `EngineCommand::{SetTrackInfo, SetSync}` / `EngineHandle::sync_pair`, master piloté par le pitch) — dérive simulée < 1 ms sur 60 s (test PI 128 vs 124,2 BPM), dérive audio réelle non mesurée ; la phase utilise une position audible estimée (position worker moins latence ring de sortie et latences Signalsmith) et le PI n'est intégré que lorsque les deux platines jouent (`EngineHandle::deck_playing`), tests unitaires verts mais compensation de latence non mesurée sur matériel ; les latences internes Signalsmith et l'état du couple maître → suiveur sont affichés dans l'UI (latence périphérique non mesurée).
- [x] Hot cues (8 pads colorés par deck, nommables, effaçables) et Beat Jump ±1/2/4/8/16 temps via seek `PlaybackControl` - validés par tests unitaires et UI compilée, non validés matériellement ; hot cues persistés par piste dans un fichier TSV du répertoire de configuration (`seamless/hot_cues.tsv`, clé chemin canonique, écriture atomique), validé par tests unitaires et test d'intégration, redémarrage réel à vérifier (MT-P2-06) ; migration SQLite en Phase 3.
- [x] Loops : boucle manuelle In/Out et boucle de longueur 1/32→32 temps (départ à la position courante) via `PlaybackControl::set_loop` et wrap par seek du worker - validées par tests unitaires et test d'intégration WAV 440/880, non validées matériellement ; le wrap réinitialise le stretch et peut produire un léger raccord.
- [x] Performance pads : Loop Roll (longueurs 1/8→2 temps, retour à la position virtuelle au relâchement), Slip (Flux, horloge virtuelle UI et reprise au seek cible) et Slicer 8 tranches momentanées (appui sur une tranche, restauration de la boucle précédente) — validés par tests unitaires (`SlipClock`, `LoopRoll`, `slice_range`) et tests d'intégration WAV 440/880 (`loop_roll_release_resumes_at_virtual_target`, `slip_scratch_release_seeks_virtual_target`), non validés matériellement (MT-P2-08).
- [x] Beatgrid avancée : premier temps automatique (`first_beat_seconds`) + éditeur par deck (décalage du premier temps, BPM/espacement, ancres multiples au temps courant, suppression, tap tempo), phase de sync calculée via `BeatGrid::phase_at` — validé par tests unitaires uniquement ; corpus réel et écoute à faire.
- Critères : dérive tonale < 5 cents sur ±20 % (test FFT 440 Hz à rates 0,8 et 1,2 vert, pas de mesure matérielle), brake/start fluide sans clic (rampe testée unitairement, écoute à faire), scratch sans clic (test de continuité et analyse spectrale synthétique ratio HF < 0,01 verts, analyse matérielle à faire), sync < 1 ms sur 60 s (simulation PI 60 s seule, mesure audio à faire), latences internes Signalsmith et état sync affichés dans l'UI (latence réelle à mesurer), `no_alloc` avec worker stretché branché vert (callback seul mesuré), beatgrid éditable alignée sur un corpus réel (tests unitaires verts), hot cues persistés (fichier TSV validé par tests unitaires/intégration, redémarrage réel MT-P2-06 à faire), Loop Roll + Slip validés par tests d'intégration (validation matérielle MT-P2-08 à faire), tests de persistance hot cues ignorés sous Miri (`cfg_attr(miri, ignore)`), CI verte.

## Phase 3 — Bibliothèque, YouTube Music, Automix

**Statut : API et UI minimale terminées, validations automatisées/mockées vertes ; validations réelles (corpus 10k, DB < 500 Mo, écoute automix, OAuth/yt-dlp réels) restant à faire.**

- [x] SQLite versionné (`PRAGMA user_version` = 2) : migration v1 (`tracks`, `tags`, `crates`, `crate_tracks`, `playlists`, `playlist_tracks`, `hot_cues`, `beatgrids`, `beatgrid_anchors`, `history`, `settings`) et v2 (`covers`, `cache_entries`, `oauth_tokens`), feature Cargo `library`, chemins de configuration OS, `rusqlite` 0.44.0 `bundled` (MIT, voir `docs/ADR-010-sqlite.md`) — validé par tests unitaires et d'intégration (mémoire et fichier) ; UI hot cues/beatgrid branchée sur SQLite et migration unique du TSV `seamless-hot-cues-v1` (fallback TSV si base absente), testée unitairement.
- [x] Import parallèle (scan récursif, SHA-256, ID3v2.3/2.4, pochettes MusicBrainz/Cover Art Archive fail-safe, doublons empreinte/artiste+titre), API testée avec transports et fournisseurs simulés ; import réel d'un corpus 10k et mesure < 2 min / DB < 500 Mo non exécutés.
- [x] Crates, playlists manuelles/smart (règles BPM/tonalité/énergie/artiste/titre/album/durée), tri multi-colonnes et recherche floue ; UI minimale (import par dossier, recherche/tri, liste A/B, création crate/smart) ; glisser-déposer vers la bibliothèque et gestion complète des crates/playlists dans l'UI non branchés.
- [x] Aide à la sélection BPM ±3 %/Camelot compatible, historique et plan automix fade/cut/tempo match — API testée ; lecture automix réelle (enchaînement audio sans silence/clic) non branchée.
- [x] YouTube Music : OAuth PKCE, tokens XSalsa20Poly1305, cache AES-256-GCM, recherche/playlists et `yt-dlp` derrière transports/runner mockés, avertissement CGU affiché dans l'UI ; aucun échange OAuth/API/yt-dlp réel validé.
- Critères restants : [ ] import réel 10k < 2 min et DB < 500 Mo, [x] smart playlists correctes en tests unitaires/intégration, [ ] automix 5 morceaux écouté sans silence/clic (plan seulement testé), [ ] OAuth + recherche + lecture YouTube Music réels ; UI 60 FPS à vérifier.

## Phase 4 — Effets, Sampler, Stems IA, 4 platines

**Statut : implémentation locale terminée (4.1 à 4.4) ; validations matérielles/CPU/SNR restant `[ ]` ; VST3/AU et Demucs ONNX différés (ADR-014/015)**

- [x] 4.1 Sound Color FX (Filter, Noise, Jet, Space) et Beat FX BPM-sync (Echo, Delay, Reverb, Flanger, Phaser, Bitcrusher, Gate, Roll, Spiral, Trans) en Rust pur, préalloués : 15 types, 3 slots par deck + 3 slots master, réglage Qté/Mix (dry/wet), paramètres par atomiques, aucun allocation dans le callback, limiteur brickwall toujours dernier ; UI 3 slots/deck + 3 master. Tests DSP/moteur/`no_alloc` verts ; validations réelles (écoute, CPU < 5 %) à faire.
- [ ] 4.1 VST3/AU sandboxé (non implémenté ; JUCE n'est pas sous licence MIT, ADR-015).
- [x] 4.2 Sampler 16 pads × 8 banques (128 pads), One-shot/Loop/Gate, routage Master + Cue, sync BPM/phase, Loop Recorder deck/master → pad sans allocation ; tests unitaires, moteur et `no_alloc`.
- [x] 4.3 Pipeline Stems OLA 2 s / overlap 0,5 s, 4 bus, EQ/filtre/gain par stem et Stems EQ ; séparateur abstrait et repli déterministe. [ ] Demucs v4 htdemucs ONNX Runtime non embarqué/validé (ADR-014).
- [x] 4.4 Mode 4 platines vue Pro (moteur `DECK_COUNT=4`, cue configurable, volumes/EQ/filtres/effets par deck), tests moteur et `no_alloc`.
- Critères : [x] tests automatisés effets, sampler, stems (OLA/mixeur), 4 platines et absence d'allocation ; [ ] CPU réel < 5 %, [ ] Demucs SNR > 40 dB et ≥ 1× temps réel, [ ] stabilité 4 platines 30 min, [ ] écoute réelle sans clic/saturation/drop.

Détail et validations restantes : [`docs/phase-4-todo.md`](phase-4-todo.md).

## Phase 5 — Matériel : MIDI, HID, DVS, MIDI Learn

**Statut : implémentation locale/backend virtuel terminée ; validations matérielles `[ ]`**

- [x] MIDI/HID abstraits + backend virtuel, parseur MIDI, mapping JSON versionné hot-reload, MIDI Learn persistant, LED feedback, écrans jogwheel Pioneer/Denon/Numark (trames locales documentées) ; UI panneau Contrôleurs.
- [x] Lua 5.4 sandboxé (`mlua`, ADR-016), API deck/fx/sampler, quota d'instructions, actions hors callback.
- [x] DVS synthétique Serato/Traktor/VirtualDJ (`src/dvs.rs`), position/pitch/speed/confidence/format, sans allocation dans le décodeur.
- [x] Critères automatisés : DDJ-400 virtuel end-to-end, MIDI Learn persisté, scripts Lua sandboxés, DVS synthétique ±1 ms, `no_alloc`.
- [ ] Validations réelles : DDJ-400/LEDs/écrans physiques, entrée phono et timecode réel Serato/Traktor/VirtualDJ, latence DVS < 2 ms, backends `midir`/`hidapi` (ADR-017).
- Détail : [`docs/phase-5-todo.md`](phase-5-todo.md).

## Phase 6 — Enregistrement, Broadcast, Vidéo, Karaoké

**Statut : implémentation locale terminée (6.1 à 6.4, pipeline vidéo CPU de référence) ; validations réelles serveur/GPU/décodage/écoute restant `[ ]`**

- [x] 6.1 Enregistrement maître : prises lock-free post-limiteur dans le moteur, WAV 24-bit (`hound`), MP3 320 (`chelys-mp3`), FLAC (`flacenc`), `.cue` ; tests d'intégration et `no_alloc` (ADR-018). [ ] Écoute réelle, session longue et limite mémoire FLAC streaming.
- [x] 6.2 Diffusion : client HTTP `PUT` Icecast/Shoutcast avec Basic Auth et en-têtes `icy-*`, MP3 320, serveur mocké ; capture OBS documentée. [ ] Flux Icecast/Shoutcast réel audible et capture OBS réelle.
- [x] 6.3 Vidéo : sondage MP4/MKV/AVI/MOV, transitions synchronisées au crossfader, LUT `.cube` trilinéaire, flou boîte, glitch déterministe, visualiseur FFT (`rustfft`), aperçu CPU et plein écran UI (ADR-019). [ ] Décodage vidéo réel, backends GPU OpenGL/Vulkan/DirectX et sortie dédiée.
- [x] 6.4 Karaoké : parseur CD+G 24 octets, palette 12 bits, tuiles 6×12, mémoire/bordure/défilement/transparence, association MP3+G, rendu 300×216 et lecture dans l'UI. [ ] Karaoké MP3+G réel lisible et synchronisé.
- Critères : [x] WAV 24-bit sans drop et `.cue` valide en tests, [x] FLAC/MP3 décodables en tests, [x] diffusion mockée et rejet 401, [x] transitions/LUT/flou/glitch/FFT et rendu CD+G testés, [x] `no_alloc` avec prise master ; [ ] Icecast audible en réel, [ ] vidéo/audio synchronisés ±1 frame visibles, [ ] karaoké réel lisible, [ ] décodage MP4/MKV/AVI/MOV et GPU réels.

Détail et validations restantes : [`docs/phase-6-todo.md`](phase-6-todo.md), ADR-018 et ADR-019.
