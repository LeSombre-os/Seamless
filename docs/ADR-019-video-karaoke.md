# ADR-019 — Pipeline vidéo CPU de référence, sondage de conteneurs et karaoké CD+G

- **Date** : 2026-12-19
- **Statut** : accepté pour le pipeline de référence et le parseur CD+G ; backend GPU et décodage conteneurs réels différés
- **Contexte** : la Phase 6 demande des sorties vidéo OpenGL/Vulkan/DirectX, les
  conteneurs MP4/MKV/AVI/MOV, des transitions synchronisées au crossfader, des
  shaders LUT/blur/glitch, des visualiseurs FFT, le plein écran et la lecture de
  karaoké MP3+G/CDG. La CI et l'environnement local n'ont pas de GPU dédié ni de
  SDK multimédia garantis, et les bibliothèques comme FFmpeg/GStreamer posent des
  questions de licence et de taille de build.

## Décision

1. `src/video.rs` fournit un pipeline CPU de référence sans nouvelle dépendance :
   `VideoFrame` RGBA, `VideoPipeline`, transitions `Cut`/`Crossfade`/`Wipe`/`Glitch`
   dont l'avancement est piloté par la position du crossfader, `ColorLut` pour les
   fichiers `.cube` (échantillonnage trilinéaire), flou boîte, glitch déterministe
   et `FftVisualizer` construit sur `rustfft` (déjà présent). Ce pipeline sert de
   référence testable et d'aperçu UI.
2. `probe_container` / `probe_file` identifient les conteneurs MP4/MOV, MKV, AVI et
   les en-têtes de flux par signature et extension. Ils ne décodent pas les flux
   vidéo : aucun backend de décodage matériel ou logiciel n'est embarqué à ce stade.
3. `src/karaoke.rs` implémente le lecteur CD+G : paquets de 24 octets, palette
   12 bits, tuiles 6×12, mémoire, bordure, défilement et transparence, rendu
   300×216, horloge de 300 paquets/s convertie depuis les trames audio.
   `KaraokeTrack::from_path` associe un MP3 à son `.cdg` de même radical ; le
   lecteur ne fait pas d'allocations dans le callback audio (le rendu et l'horloge
   vivent côté UI).
4. L'UI (`src/ui/phase6.rs`) expose le panneau Phase 6 : enregistrement/`.cue`,
   diffusion, sondage vidéo et aperçu CPU synthétique (transition, LUT, flou,
   glitch, FFT), plein écran via `ViewportCommand::Fullscreen`, chargement et
   lecture karaoké synchronisée à l'horloge UI. Le backend de fenêtre reste
   `eframe`/`egui` Glow (OpenGL).
5. Backends réels OpenGL/Vulkan/DirectX, décodage effectif MP4/MKV/AVI/MOV, sortie
   plein écran dédiée multi-écran et synchronisation visible mesurée à ±1 frame
   restent `[ ]`. Toute dépendance native ajoutée devra faire l'objet d'un nouvel
   ADR précisant licence, prérequis et tests matériels.

## Conséquences

- Les transitions, LUT, flou, glitch, FFT, sondage et rendu CD+G sont couverts par
  des tests unitaires et d'intégration hors GPU (`cargo test`), et l'UI compile
  avec la feature `phase6`.
- Les validations réelles (GPU, décodage vidéo, synchronisation ±1 frame,
  lisibilité karaoké MP3+G chantée) restent explicitement non cochées dans
  `docs/phase-6-todo.md` et `docs/manual-tests.md` (MT-P6-03 à MT-P6-05).
