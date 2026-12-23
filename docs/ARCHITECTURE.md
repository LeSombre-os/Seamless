# Architecture cible ÔÇö Seamless V2

## Vue d'ensemble

Seamless V2 est une application desktop native en Rust, local-first, organis├®e autour d'un moteur audio temps r├®el strict. L'interface, la biblioth├¿que, l'analyse, les stems IA, le r├®seau et la vid├®o vivent hors du thread audio.

```
ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ
Ôöé UI (egui/Glow) ÔÇö ÔëÑ 60 FPS                                     Ôöé
Ôöé  vues Starter / Essentials / Pro / Performance / Video      Ôöé
ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö¼ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ
                Ôöé commandes + ring buffers lock-free
ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔû╝ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ
Ôöé Core (├®tats, commandes, ├®v├®nements)                          Ôöé
Ôö£ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö¼ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö¼ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö¼ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöñ
Ôöé Deck A/B/C/D Ôöé Mixer/DSP    Ôöé Sampler       Ôöé Stems IA      Ôöé
Ôöé lecture,     Ôöé EQ, filtre,  Ôöé 16 pads       Ôöé Demucs ONNX   Ôöé
Ôöé pitch, sync  Ôöé crossfader,  Ôöé Loop recorder Ôöé 4 bus         Ôöé
Ôöé hot cues     Ôöé limiteur     Ôöé               Ôöé               Ôöé
ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö¼ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö┤ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö¼ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö┤ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö¼ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö┤ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔö¼ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ
       Ôöé              Ôöé               Ôöé               Ôöé
ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔû╝ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔû╝ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔû╝ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔû╝ÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ
Ôöé Audio I/O   Ôöé Ôöé Analyse    Ôöé Ôöé Biblioth├¿queÔöé Ôöé Streaming   Ôöé
Ôöé cpal        Ôöé Ôöé BPM, key,  Ôöé Ôöé SQLite      Ôöé Ôöé YT Music    Ôöé
Ôöé Master+Cue  Ôöé Ôöé beatgrid,  Ôöé Ôöé crates,     Ôöé Ôöé OAuth,      Ôöé
Ôöé ASIO/Core/  Ôöé Ôöé ├®nergie    Ôöé Ôöé playlists   Ôöé Ôöé yt-dlp      Ôöé
Ôöé ALSA/JACK   Ôöé Ôöé            Ôöé Ôöé             Ôöé Ôöé             Ôöé
ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ
ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ ÔöîÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÉ
Ôöé Contr├┤leurs Ôöé Ôöé DVS        Ôöé Ôöé Vid├®o       Ôöé Ôöé Broadcast   Ôöé
Ôöé MIDI/HID/LuaÔöé Ôöé timecode   Ôöé Ôöé OpenGL/     Ôöé Ôöé Icecast/    Ôöé
Ôöé             Ôöé Ôöé            Ôöé Ôöé Vulkan/DX   Ôöé Ôöé Shoutcast   Ôöé
ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ ÔööÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÇÔöÿ
```

## R├¿gles temps r├®el

1. **Thread audio = temps r├®el strict.** Aucune allocation, aucun lock bloquant, aucun log, aucune I/O, aucun appel syst├¿me.
2. **Ring buffers lock-free** entre UI/d├®codeurs et callback audio.
3. **Deux devices simultan├®s** : `MasterDevice` et `CueDevice` ind├®pendants.
4. **Limiteur brickwall master** toujours actif : ceiling `-0.3 dBFS`, look-ahead ÔëÑ `1.5 ms`.
5. **D├®codage en amont** : thread d├®di├® ÔåÆ ring buffer ÔåÆ callback. Jamais de d├®codage dans le callback.
6. **Xruns** compt├®s atomiquement et expos├®s ├á l'UI ; aucun log dans le callback.
7. **Analyse, DB, IA, r├®seau** dans des threads d├®di├®s, jamais bloquants pour l'UI ; la priorit├® syst├¿me n'est pas abaiss├®e en Phase 1 (limite connue).

## Modules

| Module | Responsabilit├® | Phase |
| --- | --- | --- |
| `dsp` | biquads, EQ 3 bandes, filtre bipolaire, crossfader, limiteur, meters, effets pr├®allou├®s | 1, 4 |
| `deck` | consommation du ring buffer, ├®tat de lecture, underruns, `PlaybackControl` atomique, contr├┤leur de sync PI | 1ÔÇô2 |
| `audio` | backends cpal, d├®codage Symphonia + seek, moteur de mixage, worker time-stretch Signalsmith, historique scratch | 1ÔÇô4 |
| `analysis` | BPM, beatgrid, tonalit├®, ├®nergie, forme d'onde | 1ÔÇô2 |
| `library` | SQLite v2, migrations, ID3, import/doublons/pochettes, recherche, crates, smart playlists, aide ├á la s├®lection, automix, OAuth YouTube Music, cache chiffr├®, yt-dlp | 3 |
| `streaming` | int├®gr├® ├á `library` en Phase 3 (OAuth, cache chiffr├®, `yt-dlp` sandbox├® derri├¿re runner mockable) | 3 |
| `controller` | MIDI, HID, mapping JSON, Lua sandbox├® | 5 |
| `dvs` | d├®codage timecode Serato/Traktor/VirtualDJ | 5 |
| `ui` | rendu egui/Glow, waveforms, vu-m├¿tres, vues | 1, 4 |
| `video` | d├®codage/rendu vid├®o, karaok├®, shaders, visualizers | 6 |
| `broadcast` | WAV/MP3/FLAC, cue, Icecast/Shoutcast | 6 |

La Phase 1 cr├®e `src/dsp/`, `src/deck/`, `src/analysis/`, `src/audio/` et `src/ui/`. La Phase 3 ajoute `src/library/` (feature Cargo `library`, modules `http`, `id3`, `import`, `rules`, `automix`, `youtube`) ; les modules `controller`, `dvs`, `video` et `broadcast` seront ajout├®s phase par phase, avec tests et ADR si une d├®pendance est introduite.

## Flux audio

```
Fichier / flux
   Ôöé d├®codage (thread d├®di├®, symphonia/ffmpeg)
   Ôû╝
Ring buffer lock-free
   Ôöé
   Ôû╝
Callback audio (cpal) ÔöÇÔöÇÔû║ Deck DSP (EQ 3 bandes, filtre, volume)
   Ôöé
   Ôû╝
Mixage (crossfader A/B/Thru)
   Ôöé
   Ôö£ÔöÇÔöÇÔû║ CueDevice (Phase 1 : deck B pr├®-crossfader)
   Ôû╝
Limiteur brickwall master (-0.3 dBFS, look-ahead ÔëÑ 1.5 ms)
   Ôöé
   ÔööÔöÇÔöÇÔû║ MasterDevice
```

## Flux audio Phase 2

```
Fichier / flux
   Ôöé d├®codage (thread d├®di├®, symphonia) + seek sur demande (handshake avec le worker)
   Ôû╝
Ring source lock-free
   Ôöé
   Ôû╝
Worker stretch (thread d├®di├®, Signalsmith Stretch, hors callback)
   Ôöé  Key Lock, pitch ┬▒12, scratch Catmull-Rom (UI case + offset), cible Slip, seek UI/scratch
   Ôöé  Rampe de vitesse brake/start (50ÔÇô2 000 ms), ring de sortie 8 192 ├®chantillons
   Ôû╝
PlaybackControl atomique ÔùäÔöÇÔöÇ UI (pitch, Key Lock, sync) / sync PI
   Ôöé
   Ôû╝
Ring de lecture lock-free
   Ôöé
   Ôû╝
Callback audio (cpal) ÔöÇÔöÇÔû║ Deck (EQ 3 bandes, filtre, volume)
   Ôöé
   Ôû╝
Mixage (crossfader A/B/Thru)
   Ôöé
   Ôö£ÔöÇÔöÇÔû║ CueDevice (Phase 1 : deck B pr├®-crossfader)
   Ôû╝
Limiteur brickwall master (-0.3 dBFS, look-ahead ÔëÑ 1.5 ms)
   Ôöé
   ÔööÔöÇÔöÇÔû║ MasterDevice
```

Le worker de stretch et le d├®codeur ne partagent jamais de lock avec le callback : seul `PlaybackControl` (atomiques) et les ring buffers `rtrb` font le lien. Le callback ne fait que consommer le ring de lecture. Au freinage, le worker ram├¿ne sa vitesse ├á z├®ro puis le moteur retire le consumer une fois la dur├®e de brake ├®coul├®e. Un seek demand├® par `PlaybackControl::request_seek` incr├®mente une g├®n├®ration : le d├®codeur fait `format.seek`, acquitte puis attend que le worker ait vid├® le ring source avant de reprendre le d├®codage ; le worker r├®initialise stretch et historique, republie la position et recharge un pr├®-roll STFT Signalsmith de 0,15 s (`Stretch::seek`) pour ├®viter les ~0,15 s de silence apr├¿s `reset`. Avec handshake, le d├®codeur seek 0,15 s en amont de la cible et le worker consomme ce pr├®-roll (ajout├® ├á l'historique scratch) avant de reprendre ├á la position exacte ; sans handshake (tests directs), le seek vise la cible et le pr├®-roll d├®cale la lecture. Le ring de sortie n'est pas purg├® : jusqu'├á ~85 ms d'anciens ├®chantillons peuvent encore ├¬tre lus. Les tests d'acceptation automatis├®s couvrent Key Lock ┬▒20 % (< 5 cents), la d├®rive PI simul├®e sur 60 s (< 1 ms), le scratch (continuit├® et ratio HF synth├®tique < 0,01) et le seek handshak├®.

Le mod├¿le `HotCueBank` (8 pads par deck) et `beat_jump_target` vivent dans `deck::pads` ; les hot cues sont charg├®s et sauvegard├®s par piste via `Library::load_hot_cues`/`save_hot_cues` en SQLite (`seamless/seamless.db`, cl├® = chemin canonique de la piste), avec repli sur le fichier TSV `seamless/hot_cues.tsv` si la base est indisponible. Au d├®marrage, `Library::import_legacy_hot_cues` importe une seule fois le TSV historique (`seamless-hot-cues-v1`, marqueur `settings`) sans ├®craser les cues d├®j├á en base. La beatgrid est ├®galement persist├®e en SQLite (`save_beatgrid`/`load_beatgrid`) et les ├®critures SQLite restent hors du callback audio. Les boutons de pad et de Beat Jump demandent un seek via `PlaybackControl`. Les boucles (manuelle In/Out ou longueur 1/32ÔåÆ32 temps) sont stock├®es dans `PlaybackControl` (`set_loop`/`loop_range`) ; le worker v├®rifie la fin de boucle apr├¿s chaque bloc et d├®clenche un seek au d├®but via le handshake, ce qui r├®initialise stretch et historique et peut laisser un l├®ger raccord (surplus Ôëñ 512 trames source et ~85 ms de ring de sortie).

Le Loop Roll, le Slip et le Slicer s'appuient sur `deck::pads` : `LoopRoll` r├®utilise la boucle worker (plage temporaire) et calcule une position virtuelle au rel├óchement ; `SlipClock` fait avancer une cible virtuelle dans `PlaybackControl` (`slip`/`slip_target`) et la sortie de scratch reprend sur cette cible ; `slice_range` d├®coupe une r├®gion en 8 tranches que l'UI active momentan├®ment dans la boucle worker puis restaure la boucle pr├®c├®dente au rel├óchement. L'horloge Slip est approxim├®e c├┤t├® UI par `dt ├ù current_rate`, pas par les trames r├®ellement rendues par le worker, et les transitions de Loop Roll/Slicer passent par le m├¬me seek avec les ~85 ms de ring de sortie non purg├®.

L'analyse fournit `first_beat_seconds` (phase la plus probable de l'enveloppe d'onset repli├®e sur la p├®riode du BPM) et la beatgrid initiale d├®marre sur ce temps. L'UI expose un `BeatGrid` ├®ditable par deck : premier temps, BPM/espacement, ancres multiples au temps courant et tap tempo (`bpm_from_taps`). Le couple master/follower est choisi par `sync_deck_pair` (auto, Master A ou Master B) ├á partir de l'├®tat publi├® par le moteur (`EngineCommand::{SetTrackInfo, SetSync}` ÔåÆ atomiques `EngineShared::{track_bpm, sync_enabled, sync_master}` ÔåÆ `EngineHandle::sync_pair`). La phase de sync est calcul├®e dans l'UI avec `BeatGrid::phase_at` ├á partir de `audible_position_frames` publi├®e par le worker : position source consomm├®e moins la latence estim├®e du ring de sortie et des latences `input_latency`/`output_latency` de Signalsmith. Le correcteur PI n'est mis ├á jour que si `deck_playing` confirme que les deux platines sont en lecture dans le callback. L'UI affiche les latences internes Signalsmith (`stretch_latency`) et le couple ma├«tre ÔåÆ suiveur (`sync_pair`) ou ┬½ Sync : inactif ┬╗. Cette compensation reste une estimation, la latence du p├®riph├®rique n'est pas mesur├®e et la d├®rive < 1 ms sur 60 s reste ├á mesurer. Un clic sur la waveform demande un seek via `PlaybackControl` et la t├¬te de lecture suit `position_frames`.

## Stockage et flux Phase 3

- **SQLite** avec `user_version` = 2 et migrations versionn├®es : `tracks`, `tags`, `crates`, `crate_tracks`, `playlists`, `playlist_tracks`, `hot_cues`, `beatgrids`, `beatgrid_anchors`, `history`, `settings` (v1) puis `covers`, `cache_entries`, `oauth_tokens` (v2). Le module `src/library/mod.rs` (feature Cargo `library`, `rusqlite` 0.44.0 `bundled`, ADR-010) fournit `Library::open` (r├®pertoire de configuration OS, `seamless/seamless.db`), `open_in_memory`, `migrate` transactionnel idempotent avec refus d'une version plus r├®cente, hot cues/beatgrid par chemin canonique, recherche floue/tri multi-colonnes, crates/playlists/smart rules, historique, pochettes, tokens OAuth et cache chiffr├®s ; aucune utilisation dans le callback audio.
- **Biblioth├¿que** : `src/library/import.rs` (scan r├®cursif, SHA-256 en parall├¿le, ID3v2.3/2.4, doublons, pochettes MusicBrainz/Cover Art Archive fail-safe), `rules.rs` (smart playlists), `automix.rs` (suggestions BPM ┬▒3 %/Camelot, plan fade/cut/tempo match), `http.rs` (trait `HttpTransport` mockable, `UreqHttp`), `youtube.rs` (OAuth PKCE, jetons XSalsa20Poly1305, cache AES-256-GCM, `yt-dlp` en sous-processus sans shell). Les tests utilisent des transports/runner simul├®s ; aucun appel r├®seau r├®el n'est fait au d├®marrage de l'UI.
- **UI** : panneau Biblioth├¿que minimal (import par dossier, recherche/tri, chargement A/B, cr├®ation crate/smart, suggestions/automix, avertissement CGU YouTube) ; hot cues et beatgrid ├®crits en SQLite, migration unique du TSV historique.
- Chemins via les r├®pertoires standard de l'OS (`XDG_*`, `AppData`, `Library`) ÔÇö jamais de chemin absolu hardcod├®.
- ├ëcritures atomiques (ID3, fichiers temporaires) ; fichiers audio personnels toujours en lecture seule.
- Cache YouTube chiffr├® AES-GCM, tokens OAuth chiffr├®s XSalsa20Poly1305 compatible libsodium ; cl├®s 32 octets fournies par l'appelant et jamais stock├®es en base (protection de la cl├® ma├«tresse via trousseau OS ├á brancher).

## Flux audio Phase 4 (4.1 effets)

```
Deck : EQ 3 bandes ÔåÆ filtre bipolaire ÔåÆ effets du deck (3 slots, dry/wet) ÔöÇÔöÇÔû║ cue B (post-effets deck)
                                                Ôöé
                                                Ôû╝
Mixage crossfader A/B/Thru ├ù volume master ÔåÆ effets master (3 slots, dry/wet)
                                                Ôöé
                                                Ôû╝
Limiteur brickwall master (-0.3 dBFS, look-ahead ÔëÑ 1.5 ms) ÔåÆ MasterDevice
```

- `src/dsp/effects.rs` impl├®mente `EffectKind` (Bypass + 15 effets), `EffectSlot` et `EffectChain<const N: usize>` avec buffers, filtres et ├®tats allou├®s ├á la construction ; aucun buffer n'est cr├®├® ni lib├®r├® dans `Engine::render`.
- `EngineHandle::set_deck_effect`/`set_master_effect` publient type, Qt├® et Mix par atomiques dans `EngineShared` ; le callback les relit par bloc. Les effets rythmiques utilisent le BPM du deck publi├® par `track_bpm()` (120 par d├®faut).
- Les 3 effets de chaque deck sont appliqu├®s apr├¿s EQ/filtre et avant le cue B ; les 3 effets master sont appliqu├®s apr├¿s le mixage et **avant** le limiteur brickwall, qui reste toujours le dernier ├®tage de la cha├«ne master.
- Validation locale automatis├®e : tests DSP (bypass transparent, chaque effet born├®/non silencieux), tests moteur (param├¿tres born├®s, effet actif audible, limiteur dernier) et test `no_alloc` avec 3 effets/deck + 3 master actifs. Les validations r├®elles d'├®coute, de CPU < 5 % et de stabilit├® restent ├á faire (`MT-P4-01`, `docs/phase-4-todo.md`).
- 4.2 sampler, 4.3 stems Demucs ONNX et 4.4 mode 4 platines ne sont pas encore impl├®ment├®s ; l'h├┤te VST3/AU sandbox├® reste ├á concevoir (ADR/licence).

## S├®curit├® et vie priv├®e

- 100 % local par d├®faut ; aucune t├®l├®m├®trie.
- `yt-dlp` en sous-processus sandbox├®, jamais dans le thread audio, sans contournement DRM.
- Scripts Lua sandbox├®s : pas d'I/O ni d'`os`, quota d'instructions.
- Aucun secret dans le d├®p├┤t ; tokens via coffre chiffr├® ou variables d'environnement.

## Tests et CI

- Tests unitaires par module + tests d'int├®gration + sc├®narios manuels dans `docs/manual-tests.md`.
- CI GitHub Actions sur `push` et `pull_request` : Ubuntu, macOS, Windows.
- `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, sanitizers, Miri.
- Les sanitizers utilisent `--no-default-features --features audio` (moteur, d├®codage, callbacks, worker Signalsmith) ; Miri reste sur `--no-default-features` car cpal/eframe/Signalsmith reposent sur des FFI non support├®es. Les jobs qui compilent `audio` installent `clang` et `libclang-dev` (bindgen).
- Couverture ÔëÑ 60 % sur `audio/` et `analysis/` ├á partir de la Phase 1 : mesur├®e ├á Ôëê 73,4 % pour `audio/` et > 95 % pour `analysis/` ; le job CI `Coverage` v├®rifie le seuil global testable. ASIO/JACK et le mat├®riel r├®el rel├¿vent des tests manuels.

## Flux audio Phase 4 (sampler, stems, 4 platines)

- Le moteur gere `DECK_COUNT = 4` (A/B/C/D). Le crossfader et la sync restent sur A/B ; C/D sont mixees par leur volume et le cue est selectionnable (`EngineShared::cue_deck`). Chaque deck possede EQ 3 bandes, filtre bipolaire, 3 slots d'effets et publie underruns/lecture/track BPM.
- Le sampler prealloue 128 pads (8 banques x 16), avec modes One-shot/Loop/Gate, routage Master/Cue et sync BPM/phase (`master_beat_phase`). Les commandes `EngineCommand` transferent samples et captures par `Arc<SamplerSample>` ; les anciens samples sont retires vers l'UI via un ring dedie (`EngineHandle::drain_retired`), jamais liberes dans le callback.
- Le Loop Recorder cree un `Arc<SamplerSample>` cote UI et le remplit via `Arc::get_mut` dans le callback (`CaptureSource::Deck` post-effets ou `Master` post-limiteur) sans allocation.
- Les Stems (`src/audio/stems.rs`) fournissent le fenetrage OLA 2 s / overlap 0,5 s, 4 bus et `StemsMixer` prealloue (EQ/filtre/gain par stem, mode Stems EQ). Le separateur est un trait ; le repli deterministe sert aux tests. Demucs ONNX Runtime n'est pas embarque (ADR-014).
- Ordre du callback par bloc : rendu des 4 decks -> EQ -> filtre -> effets deck -> mixage A/B + C/D + volume master -> sampler -> effets master -> limiteur master -> cue limiter. Le limiteur master reste toujours le dernier etage.
- `tests/no_alloc.rs` couvre le rendu avec effets actifs et sampler actif.

## Contr├┤leurs, scripts Lua et DVS (Phase 5)

- `src/controller/` definit les traits `MidiBackend` et `HidBackend` avec des backends virtuels en memoire (`VirtualMidiBackend`, `VirtualHidBackend`) ; aucun backend materiel (`midir`/`hidapi`) n'est compile par defaut (ADR-017, CI sans libudev).
- `MidiInput` et `HidInput` exposent enumeration, ouverture, polling et envoi. Le mapping JSON versionne (`version: 1`) vit dans `MappingStore` avec sauvegarde atomique par fichier, MIDI Learn (`arm_learn` puis `handle_message`) et rechargement a chaud (`reload_if_changed`).
- Les ecrans jogwheel Pioneer/Denon/Numark utilisent des trames locales documentees et `display_text` ; les LED sortent via `send_led_feedback` (Note On 127 / Note Off 0).
- `LuaSandbox` (`mlua 0.12.3`, Lua 5.4 vendored, ADR-016) retire os/io/package/debug/dofile/loadfile/load/require/coroutine/string.dump, expose deck/fx/sampler et applique un quota d'instructions par hook. Les callbacks produisent des `ScriptAction` consommees hors callback audio.
- `src/dvs.rs` genere et decode un timecode stereo synthetique en quadrature (Serato 1 kHz, Traktor 2 kHz, VirtualDJ 1,5 kHz) : `DvsDecoder::process_block` est sans allocation, retourne position/pitch/vitesse/confiance/format et ignore silence/NaN/entree impaire. Les protocoles reels et l'entree phono restent a valider.

## Enregistrement, diffusion, video et karaoke (Phase 6)

- Le moteur expose deux prises master lock-free (`MASTER_TAP_COUNT = 2`) alimentees apres le limiteur brickwall ; l'attache/detachement passe par le ring de commandes et les producteurs retires sont liberes hors callback (`retire_taps` / `drain_retired`).
- `src/audio/record.rs` encode en WAV 24-bit (`hound`), MP3 320 (`chelys-mp3`) ou FLAC (`flacenc`, echantillons accumules en memoire jusqu'a l'arret) dans un thread dedie et ecrit les feuilles `.cue`. `src/broadcast.rs` envoie le MP3 320 en HTTP `PUT` vers Icecast/Shoutcast avec `Authorization: Basic` et en-tetes `icy-*` (ADR-018).
- `src/video.rs` fournit le pipeline CPU de reference : sondage de conteneurs MP4/MKV/AVI/MOV, transitions `Cut`/`Crossfade`/`Wipe`/`Glitch` pilotees par le crossfader, `ColorLut` `.cube` trilineraire, flou boite, glitch deterministe et `FftVisualizer` (`rustfft`). Aucun decodage video reel ni backend GPU n'est embarque (ADR-019).
- `src/karaoke.rs` parse les paquets CD+G de 24 octets (palette 12 bits, tuiles 6x12, memoire/bordure/defilement/transparence), associe MP3 et `.cdg` et rend en 300x216 a 300 paquets/s.
- `src/ui/phase6.rs` expose le panneau enregistrement/`.cue`, diffusion, video (apercu CPU synthetique, LUT, flou, glitch, FFT, plein ecran) et karaoke (lancement sur la platine A). Les validations materielles, serveur et GPU restent `[ ]`.

## Phase 7 : diagnostics, import en arrière-plan, thème et packaging

- `src/diagnostics.rs` expose `AudioSnapshot::capture` (lecture d'atomics hors callback) et `DiagnosticsMonitor` (journal circulaire préalloué de 64 deltas) ; le panneau Diagnostics de l'UI affiche santé, xruns, underruns, erreurs device, buffer, latences internes, slots occupés et journal.
- `src/library/background.rs` exécute l'import bibliothèque dans un thread dédié avec sa propre connexion SQLite (WAL + busy_timeout), progression et agrégation des erreurs, sans bloquer l'UI. L'onglet Bibliothèque accepte une liste de chemins collés (un fichier ou dossier par ligne, guillemets et doublons gérés) et propose un sélecteur modal egui interne (`src/ui/library_picker.rs`) basé sur `std::fs`, sans dépendance externe.
- `src/ui/theme.rs` définit les thèmes sombre Encre/Ambre/Cyan et clair, les cartes, pastilles, boutons, VU-mètres segmentés, helpers adaptés au thème et contrastes WCAG testés ; `src/ui/app.rs` regroupe les decks en cartes, le mixeur et les racks (Sampler, Stems, Contrôleurs, Phase 6, Diagnostics, Bibliothèque, Préférences / Sauvegarde).
- `src/config.rs` centralise `config_dir()` (répertoire standard OS) et `write_atomic` (fichier temporaire voisin puis renommage) ; `src/ui/preferences.rs` persiste thème/vue/sampler/stems dans `preferences.json` avec repli sur les défauts, et `src/controller/mapping.rs` place le mapping dans `mapping.json`. `src/library/backup.rs` exporte/importe transactionnellement crates, playlists et membres par chemin de piste ; `src/ui/backup.rs` produit la sauvegarde portable `seamless-backup` v1 (préférences, mapping, collections, sans secrets) restaurée par remplacement confirmé.
- `src/video.rs` ajoute `VideoDecoder`, `FfmpegDecoder` (binaires ffmpeg/ffprobe externes, sans shell), `VideoSync` et `SynchronizedVideo` ; les frames restent CPU et l'affichage utilise eframe/Glow. Le panneau Phase 6 permet de décoder la première image A/B.
- `src/audio/record.rs` encode le FLAC par blocs (`FlacWriter`) et crée le sink avant le thread ; la diffusion initialise la connexion et l'encodeur MP3 dans `start`. Les erreurs initiales sont immédiates et `Drop` désactive les prises master.
- Packaging : `docs/packaging.md` et scripts `scripts/build-release.ps1`/`.sh` (archive + SHA-256, sans signature) ; licences : `docs/licences.md`, `deny.toml`, `.github/workflows/license.yml` et ADR-021.

## Mode Auto-DJ (Phase 7)

- `src/library/auto_dj.rs` porte le cœur pur et testable : file `AutoDjQueue`, configuration `AutoDjConfig`, machine à états (`Idle`, `Preparing`, `Playing`, `Syncing`, `Crossfading`, `LoadingNext`, `Paused`, `Takeover`, `Error`), sélection séquentielle ou `Smart` avec repli progressif et anti-répétition, planification `Fade`/`Cut`/`TempoMatch`, points d'entrée/sortie sur beatgrid et hot cues, rampes de tempo/phase, échange de basses conditionné à une analyse entrante réelle, reprise manuelle, pause, fondu d'urgence et gestion des échecs.
- `src/ui/auto_dj.rs` expose `AutoDjHost` (observation, chargement, application des commandes, détails de piste) et `AutoDjRuntime`, qui consomme les événements de la machine, exécute les chargements et réinjecte sélections/résultats dans une boucle bornée.
- `src/ui/app.rs` implémente l'hôte sur `SeamlessApp` : lecture des atomics du moteur hors callback, chargement via `load_deck`/`PlaybackControl`, traduction des commandes en `EngineHandle`/`PlaybackControl` et restauration des réglages manuels. Le panneau Auto-DJ choisit la source (Bibliothèque, Crate, Playlist, Historique), la sélection, la politique de transition et la durée de fondu, et expose les contrôles et l'état de session. La configuration et la file sont persistées dans la table SQLite `settings` (`auto_dj.config.v1`, `auto_dj.queue.v1`), l'historique passe par `Library::record_history`.
- Le callback audio et l'ordre du moteur (limiteur brickwall master dernier étage) restent inchangés : l'Auto-DJ n'écrit que les mêmes atomiques et commandes que l'UI.
- Tests : 35 tests unitaires du cœur, 4 tests de l'exécuteur à hôte factice et 3 tests d'intégration SQLite ; scénarios manuels `MT-AUTODJ-01` à `MT-AUTODJ-10` dans `docs/manual-tests.md` (validations réelles restant `[ ]`).