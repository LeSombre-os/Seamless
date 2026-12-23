# Roadmap ÔÇö Seamless V2

Ordre strictement bloquant. Chaque phase se termine par : tests verts ÔåÆ CI verte ÔåÆ push sur `V2` ÔåÆ validation utilisateur. Aucune phase suivante sans tous les crit├¿res coch├®s.

## Phase 0 ÔÇö Fondations projet et d├®p├┤t GitHub

**Statut : valid├®e techniquement ÔÇö en attente de validation utilisateur**

- [x] Audit du d├®p├┤t existant (`docs/AUDIT-DEPOT.md`)
- [x] Strat├®gie de d├®p├┤t appliqu├®e : branche `V2`, archive `legacy/v1.2.1/`, `main` intacte (`docs/ADR-001-strategie-depot.md`)
- [x] ADR stack Rust (`docs/ADR-000-stack.md`)
- [x] Squelette Rust compilant (`Cargo.toml`, `src/lib.rs`, `src/main.rs`, `tests/smoke.rs`)
- [x] `rustfmt`, `clippy`, presets sanitizers, Miri
- [x] `.github/workflows/ci.yml` : build, tests, sanitizers, format sur `push` et `pull_request`
- [x] `.gitignore` et `.gitattributes` (LFS pour les mod├¿les)
- [x] CI verte sur le commit pouss├® (3 OS)
- [x] `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release` OK
- [x] Revue `code-reviewer` avant push (`docs/reviews/`) et corrections v├®rifi├®es

**Crit├¿res d'acceptation**
- [x] CI passe sur le commit pouss├® (Ubuntu, macOS, Windows).
- [x] Build local + tests + format OK.
- [x] Aucun secret, aucun binaire de build commit├®.

> **UBSan** : non expos├® par `rustc` ; remplac├® par Miri et les contr├┤les d'overflow (`ADR-002`).

## Phase 1 ÔÇö C┼ôur audio + UI minimale + analyse BPM/Key

**Statut : impl├®ment├®e, pouss├®e et CI verte ; validation mat├®rielle en attente**

Les sc├®narios mat├®riels restant ├á ex├®cuter sont consign├®s dans [`manual-tests.md`](manual-tests.md#report├®s--validations-mat├®rielles-de-la-phase-1) ; la Phase 2 d├®marre sur d├®cision utilisateur du 2026-12-15 sans attendre ces validations.

- [x] Backends `cpal` : WASAPI, CoreAudio, ALSA ; ASIO et JACK optionnels. ASIO requiert le SDK Steinberg et reste ├á valider sur mat├®riel.
- [x] Deux streams Master + Cue, callback lock-free, ring buffers `rtrb`; la taille de buffer est celle du p├®riph├®rique, le choix 64/128/256 reste ├á exposer.
- [x] Deck : Play/Pause/Stop, d├®codage MP3/WAV/FLAC/AIFF/OGG/AAC/M4A, cue au d├®but. Seek, boucle et pitch sont des placeholders.
- [x] Mixage : EQ 3 bandes full kill, filtre bipolaire, crossfader A/B/Thru (Smooth/Scratch/Dip), limiteur brickwall, vu-m├¿tres.
- [x] Analyse offline : BPM, tonalit├® chromagramme + Krumhansl-Schmuckler (Camelot), beatgrid initiale sur la dur├®e (├®dition, d├®calage et gestion ┬¢/├ù2 report├®s en Phase 2), ├®nergie, forme d'onde low/mid/high.
- [x] UI minimale : 2 platines, crossfader, EQ, filtre, pitch, Play/Cue, waveform OpenGL via egui/Glow, mode sombre, FPS/xruns.
- [x] Tests locaux : 74 tests verts avec `app` (67 lib + 7 int├®gration), 41 sans features par d├®faut, z├®ro allocation et z├®ro d├®sallocation sur 1000 rendus, clippy et fmt verts.
- [ ] Latence < 10 ms mesur├®e sur mat├®riel r├®el.
- [ ] Z├®ro xrun sur 10 minutes.
- [ ] Corpus r├®el de 10 morceaux : BPM ÔëÑ 95 %, tonalit├® ÔëÑ 80 %.
- [ ] Waveforms ├á 60 FPS sur 5 minutes.
- [x] Coverage ÔëÑ 60 % sur `audio/` et `analysis/` : mesure locale `audio/backend` 60,57 %, `audio/decode` 63,11 %, `audio/engine` 93,12 % (agr├®gat `audio/` Ôëê 73,4 %), `analysis/` > 95 %. Job CI `Coverage` ajout├® (seuil global testable 60 %).
- [x] CI verte sur le commit pouss├® (3 OS) : run `49640231246`, 8/8 jobs verts sur `b8b9467` (Format, 3 OS, Coverage, ASan, TSan, Miri cibl├®).

**Crit├¿res d'acceptation** : limiteur Ôëñ -0,3 dBFS (test automatis├®), z├®ro allocation callback (test automatis├®), CI verte, puis validation mat├®rielle des points ci-dessus.

## Phase 2 ÔÇö Pr├®cision, time-stretch et performance

**Statut : en cours - time-stretch/Key Lock, brake/start, beatgrid ├®ditable, hot cues persist├®s (fichier config)/Beat Jump, loops, Loop Roll, Slip, Slicer et sync partielle, non valid├®s mat├®riellement**

- [x] Time-stretch/Key Lock via Signalsmith Stretch (MIT, remplace RubberBand GPL ; voir `docs/ADR-009-signalsmith-stretch.md`), pitch ┬▒12 demi-tons, scratch cubique partiel (historique 3 s, offset positif born├®, seek de reprise fiabilis├® par handshake g├®n├®rationnel d├®codeur/worker et pr├®-roll STFT de 0,15 s apr├¿s reset).
- [x] Brake/start configurable : dur├®es 50ÔÇô2000 ms, rampe de vitesse dans le worker (ring de sortie r├®duit ├á 8 192 ├®chantillons), sliders UI et bouton Stop avec freinage ÔÇö valid├® par tests unitaires, pas encore ├á l'├®coute mat├®rielle.
- [x] Sync tempo + phase entre deux decks (correcteur PI c├┤t├® UI, s├®lection du master auto/A/B UI et ├®tat ma├«tre/BPM c├┤t├® moteur via `EngineCommand::{SetTrackInfo, SetSync}` / `EngineHandle::sync_pair`, master pilot├® par le pitch) ÔÇö d├®rive simul├®e < 1 ms sur 60 s (test PI 128 vs 124,2 BPM), d├®rive audio r├®elle non mesur├®e ; la phase utilise une position audible estim├®e (position worker moins latence ring de sortie et latences Signalsmith) et le PI n'est int├®gr├® que lorsque les deux platines jouent (`EngineHandle::deck_playing`), tests unitaires verts mais compensation de latence non mesur├®e sur mat├®riel ; les latences internes Signalsmith et l'├®tat du couple ma├«tre ÔåÆ suiveur sont affich├®s dans l'UI (latence p├®riph├®rique non mesur├®e).
- [x] Hot cues (8 pads color├®s par deck, nommables, effa├ºables) et Beat Jump ┬▒1/2/4/8/16 temps via seek `PlaybackControl` - valid├®s par tests unitaires et UI compil├®e, non valid├®s mat├®riellement ; hot cues persist├®s par piste dans un fichier TSV du r├®pertoire de configuration (`seamless/hot_cues.tsv`, cl├® chemin canonique, ├®criture atomique), valid├® par tests unitaires et test d'int├®gration, red├®marrage r├®el ├á v├®rifier (MT-P2-06) ; migration SQLite en Phase 3.
- [x] Loops : boucle manuelle In/Out et boucle de longueur 1/32ÔåÆ32 temps (d├®part ├á la position courante) via `PlaybackControl::set_loop` et wrap par seek du worker - valid├®es par tests unitaires et test d'int├®gration WAV 440/880, non valid├®es mat├®riellement ; le wrap r├®initialise le stretch et peut produire un l├®ger raccord.
- [x] Performance pads : Loop Roll (longueurs 1/8ÔåÆ2 temps, retour ├á la position virtuelle au rel├óchement), Slip (Flux, horloge virtuelle UI et reprise au seek cible) et Slicer 8 tranches momentan├®es (appui sur une tranche, restauration de la boucle pr├®c├®dente) ÔÇö valid├®s par tests unitaires (`SlipClock`, `LoopRoll`, `slice_range`) et tests d'int├®gration WAV 440/880 (`loop_roll_release_resumes_at_virtual_target`, `slip_scratch_release_seeks_virtual_target`), non valid├®s mat├®riellement (MT-P2-08).
- [x] Beatgrid avanc├®e : premier temps automatique (`first_beat_seconds`) + ├®diteur par deck (d├®calage du premier temps, BPM/espacement, ancres multiples au temps courant, suppression, tap tempo), phase de sync calcul├®e via `BeatGrid::phase_at` ÔÇö valid├® par tests unitaires uniquement ; corpus r├®el et ├®coute ├á faire.
- Crit├¿res : d├®rive tonale < 5 cents sur ┬▒20 % (test FFT 440 Hz ├á rates 0,8 et 1,2 vert, pas de mesure mat├®rielle), brake/start fluide sans clic (rampe test├®e unitairement, ├®coute ├á faire), scratch sans clic (test de continuit├® et analyse spectrale synth├®tique ratio HF < 0,01 verts, analyse mat├®rielle ├á faire), sync < 1 ms sur 60 s (simulation PI 60 s seule, mesure audio ├á faire), latences internes Signalsmith et ├®tat sync affich├®s dans l'UI (latence r├®elle ├á mesurer), `no_alloc` avec worker stretch├® branch├® vert (callback seul mesur├®), beatgrid ├®ditable align├®e sur un corpus r├®el (tests unitaires verts), hot cues persist├®s (fichier TSV valid├® par tests unitaires/int├®gration, red├®marrage r├®el MT-P2-06 ├á faire), Loop Roll + Slip valid├®s par tests d'int├®gration (validation mat├®rielle MT-P2-08 ├á faire), tests de persistance hot cues ignor├®s sous Miri (`cfg_attr(miri, ignore)`), CI verte.

## Phase 3 ÔÇö Biblioth├¿que, YouTube Music, Automix

**Statut : API et UI minimale termin├®es, validations automatis├®es/mock├®es vertes ; validations r├®elles (corpus 10k, DB < 500 Mo, ├®coute automix, OAuth/yt-dlp r├®els) restant ├á faire.**

- [x] SQLite versionn├® (`PRAGMA user_version` = 2) : migration v1 (`tracks`, `tags`, `crates`, `crate_tracks`, `playlists`, `playlist_tracks`, `hot_cues`, `beatgrids`, `beatgrid_anchors`, `history`, `settings`) et v2 (`covers`, `cache_entries`, `oauth_tokens`), feature Cargo `library`, chemins de configuration OS, `rusqlite` 0.44.0 `bundled` (MIT, voir `docs/ADR-010-sqlite.md`) ÔÇö valid├® par tests unitaires et d'int├®gration (m├®moire et fichier) ; UI hot cues/beatgrid branch├®e sur SQLite et migration unique du TSV `seamless-hot-cues-v1` (fallback TSV si base absente), test├®e unitairement.
- [x] Import parall├¿le (scan r├®cursif, SHA-256, ID3v2.3/2.4, pochettes MusicBrainz/Cover Art Archive fail-safe, doublons empreinte/artiste+titre), API test├®e avec transports et fournisseurs simul├®s ; import r├®el d'un corpus 10k et mesure < 2 min / DB < 500 Mo non ex├®cut├®s.
- [x] Crates, playlists manuelles/smart (r├¿gles BPM/tonalit├®/├®nergie/artiste/titre/album/dur├®e), tri multi-colonnes et recherche floue ; UI minimale (import par dossier, recherche/tri, liste A/B, cr├®ation crate/smart) ; glisser-d├®poser vers la biblioth├¿que et gestion compl├¿te des crates/playlists dans l'UI non branch├®s.
- [x] Aide ├á la s├®lection BPM ┬▒3 %/Camelot compatible, historique et plan automix fade/cut/tempo match ÔÇö API test├®e ; lecture automix r├®elle (encha├«nement audio sans silence/clic) non branch├®e.
- [x] YouTube Music : OAuth PKCE, tokens XSalsa20Poly1305, cache AES-256-GCM, recherche/playlists et `yt-dlp` derri├¿re transports/runner mock├®s, avertissement CGU affich├® dans l'UI ; aucun ├®change OAuth/API/yt-dlp r├®el valid├®.
- Crit├¿res restants : [ ] import r├®el 10k < 2 min et DB < 500 Mo, [x] smart playlists correctes en tests unitaires/int├®gration, [ ] automix 5 morceaux ├®cout├® sans silence/clic (plan seulement test├®), [ ] OAuth + recherche + lecture YouTube Music r├®els ; UI 60 FPS ├á v├®rifier.

## Phase 4 ÔÇö Effets, Sampler, Stems IA, 4 platines

**Statut : impl├®mentation locale termin├®e (4.1 ├á 4.4) ; validations mat├®rielles/CPU/SNR restant `[ ]` ; VST3/AU et Demucs ONNX diff├®r├®s (ADR-014/015)**

- [x] 4.1 Sound Color FX (Filter, Noise, Jet, Space) et Beat FX BPM-sync (Echo, Delay, Reverb, Flanger, Phaser, Bitcrusher, Gate, Roll, Spiral, Trans) en Rust pur, pr├®allou├®s : 15 types, 3 slots par deck + 3 slots master, r├®glage Qt├®/Mix (dry/wet), param├¿tres par atomiques, aucun allocation dans le callback, limiteur brickwall toujours dernier ; UI 3 slots/deck + 3 master. Tests DSP/moteur/`no_alloc` verts ; validations r├®elles (├®coute, CPU < 5 %) ├á faire.
- [ ] 4.1 VST3/AU sandbox├® (non impl├®ment├® ; JUCE n'est pas sous licence MIT, ADR-015).
- [x] 4.2 Sampler 16 pads ├ù 8 banques (128 pads), One-shot/Loop/Gate, routage Master + Cue, sync BPM/phase, Loop Recorder deck/master ÔåÆ pad sans allocation ; tests unitaires, moteur et `no_alloc`.
- [x] 4.3 Pipeline Stems OLA 2 s / overlap 0,5 s, 4 bus, EQ/filtre/gain par stem et Stems EQ ; s├®parateur abstrait et repli d├®terministe. [ ] Demucs v4 htdemucs ONNX Runtime non embarqu├®/valid├® (ADR-014).
- [x] 4.4 Mode 4 platines vue Pro (moteur `DECK_COUNT=4`, cue configurable, volumes/EQ/filtres/effets par deck), tests moteur et `no_alloc`.
- Crit├¿res : [x] tests automatis├®s effets, sampler, stems (OLA/mixeur), 4 platines et absence d'allocation ; [ ] CPU r├®el < 5 %, [ ] Demucs SNR > 40 dB et ÔëÑ 1├ù temps r├®el, [ ] stabilit├® 4 platines 30 min, [ ] ├®coute r├®elle sans clic/saturation/drop.

D├®tail et validations restantes : [`docs/phase-4-todo.md`](phase-4-todo.md).

## Phase 5 ÔÇö Mat├®riel : MIDI, HID, DVS, MIDI Learn

**Statut : impl├®mentation locale/backend virtuel termin├®e ; validations mat├®rielles `[ ]`**

- [x] MIDI/HID abstraits + backend virtuel, parseur MIDI, mapping JSON versionn├® hot-reload, MIDI Learn persistant, LED feedback, ├®crans jogwheel Pioneer/Denon/Numark (trames locales document├®es) ; UI panneau Contr├┤leurs.
- [x] Lua 5.4 sandbox├® (`mlua`, ADR-016), API deck/fx/sampler, quota d'instructions, actions hors callback.
- [x] DVS synth├®tique Serato/Traktor/VirtualDJ (`src/dvs.rs`), position/pitch/speed/confidence/format, sans allocation dans le d├®codeur.
- [x] Crit├¿res automatis├®s : DDJ-400 virtuel end-to-end, MIDI Learn persist├®, scripts Lua sandbox├®s, DVS synth├®tique ┬▒1 ms, `no_alloc`.
- [ ] Validations r├®elles : DDJ-400/LEDs/├®crans physiques, entr├®e phono et timecode r├®el Serato/Traktor/VirtualDJ, latence DVS < 2 ms, backends `midir`/`hidapi` (ADR-017).
- D├®tail : [`docs/phase-5-todo.md`](phase-5-todo.md).

## Phase 6 ÔÇö Enregistrement, Broadcast, Vid├®o, Karaok├®

**Statut : impl├®mentation locale termin├®e (6.1 ├á 6.4, pipeline vid├®o CPU de r├®f├®rence) ; validations r├®elles serveur/GPU/d├®codage/├®coute restant `[ ]`**

- [x] 6.1 Enregistrement ma├«tre : prises lock-free post-limiteur dans le moteur, WAV 24-bit (`hound`), MP3 320 (`chelys-mp3`), FLAC (`flacenc`), `.cue` ; tests d'int├®gration et `no_alloc` (ADR-018). [ ] ├ëcoute r├®elle, session longue et limite m├®moire FLAC streaming.
- [x] 6.2 Diffusion : client HTTP `PUT` Icecast/Shoutcast avec Basic Auth et en-t├¬tes `icy-*`, MP3 320, serveur mock├® ; capture OBS document├®e. [ ] Flux Icecast/Shoutcast r├®el audible et capture OBS r├®elle.
- [x] 6.3 Vid├®o : sondage MP4/MKV/AVI/MOV, transitions synchronis├®es au crossfader, LUT `.cube` trilin├®aire, flou bo├«te, glitch d├®terministe, visualiseur FFT (`rustfft`), aper├ºu CPU et plein ├®cran UI (ADR-019). [ ] D├®codage vid├®o r├®el, backends GPU OpenGL/Vulkan/DirectX et sortie d├®di├®e.
- [x] 6.4 Karaok├® : parseur CD+G 24 octets, palette 12 bits, tuiles 6├ù12, m├®moire/bordure/d├®filement/transparence, association MP3+G, rendu 300├ù216 et lecture dans l'UI. [ ] Karaok├® MP3+G r├®el lisible et synchronis├®.
- Crit├¿res : [x] WAV 24-bit sans drop et `.cue` valide en tests, [x] FLAC/MP3 d├®codables en tests, [x] diffusion mock├®e et rejet 401, [x] transitions/LUT/flou/glitch/FFT et rendu CD+G test├®s, [x] `no_alloc` avec prise master ; [ ] Icecast audible en r├®el, [ ] vid├®o/audio synchronis├®s ┬▒1 frame visibles, [ ] karaok├® r├®el lisible, [ ] d├®codage MP4/MKV/AVI/MOV et GPU r├®els.

D├®tail et validations restantes : [`docs/phase-6-todo.md`](phase-6-todo.md), ADR-018 et ADR-019.

## Phase 7 — Bêta club : télémétrie, checklist matérielle, packaging

**Statut : implémentation locale terminée ; validations matérielles, machines vierges et signatures `[ ]`**

- [x] 7.1 Télémétrie locale : `AudioSnapshot::capture`, `DiagnosticsMonitor`, latences internes buffer/limiteur, slots occupés, panneau UI Diagnostics ; tests unitaires/intégration et `no_alloc`.
- [x] 7.2 Checklist matérielle guidée et scénarios MT-P7-01/02 documentés ; validation réelle 10 min/30 min, latence < 10 ms et 60 FPS restant `[ ]`.
- [x] 7.3 Packaging : `docs/packaging.md`, scripts `build-release.ps1`/`build-release.sh` avec archive et SHA-256 ; exécution réelle sur machines vierges, signatures Authenticode/codesign/notarytool/GPG et CI de release restant `[ ]`.
- [x] Décodage vidéo réel via backend FFmpeg externe (`FfmpegDecoder`, `VideoSync`, `SynchronizedVideo`, ADR-020) ; rendu GPU réel et sync visible ±1 frame restant `[ ]`.
- [x] Import bibliothèque en arrière-plan (`BackgroundImporter`, SQLite WAL/busy_timeout), UI refondue (thème Encre/Ambre/Cyan, rail de transport, cartes decks, VU-mètres segmentés, panneau Diagnostics) et tests thème.
- [x] Automatisation licences : `docs/licences.md`, `deny.toml` et workflow CI `Licences` (ADR-021) ; `cargo-about` et notices de distribution restant à faire.
- [x] 7.4 Thème clair/sombre et helpers WCAG, préférences UI persistantes (`preferences.json`), mapping dans la configuration OS (`mapping.json`), sauvegarde/restauration portable `seamless-backup` v1 (préférences, mapping, crates/playlists/membres, sans secrets) et panneau Préférences / Sauvegarde ; validation visuelle réelle du thème clair et restauration sur machine vierge restant `[ ]`.
- [x] Mode Auto-DJ : machine à états (`src/library/auto_dj.rs`, 35 tests), exécuteur UI (`src/ui/auto_dj.rs`, 4 tests), panneau et persistance SQLite (`src/ui/app.rs`, `tests/auto_dj.rs`, 3 tests), scénarios `MT-AUTODJ-01` à `MT-AUTODJ-10` ; validation réelle en club, écoute des transitions et session de 30 min restant `[ ]`.
- Détail : [`docs/phase-7-todo.md`](phase-7-todo.md), [`docs/packaging.md`](packaging.md), [`docs/auto-dj-mode.md`](auto-dj-mode.md), ADR-020 et ADR-021.