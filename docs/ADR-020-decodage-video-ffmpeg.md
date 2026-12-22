# ADR-020 — Décodage vidéo réel via binaires externes FFmpeg et synchronisation audio/vidéo

- **Date** : 2026-12-22
- **Statut** : accepté ; complète l'ADR-019 (pipeline CPU de référence et sondage de conteneurs)
- **Contexte** : l'ADR-019 laissait le décodage effectif MP4/MKV/AVI/MOV et la
  synchronisation mesurée à ±1 frame en `[ ]`. La CI ne garantit ni GPU dédié ni
  SDK multimédia, et lier FFmpeg (libav*) ajouterait une dépendance native lourde,
  des contraintes de licence et de build. Un binaire `ffmpeg`/`ffprobe` externe est
  toutefois couramment installé par les utilisateurs et disponible localement.

## Décision

1. `src/video.rs` expose le trait public `VideoDecoder` (images `VideoFrame` RGBA
   produites côté CPU, `next_frame`, `close`). Le backend `FfmpegDecoder` lance
   `ffprobe` pour lire les dimensions du premier flux vidéo puis `ffmpeg` en
   sous-processus (`-f rawvideo -pix_fmt rgba pipe:1`) pour produire les images.
   Les arguments sont passés directement à `Command` sans shell. `close` et `Drop`
   tuent et attendent le processus. Les binaires sont résolus via
   `SEAMLESS_FFMPEG`/`SEAMLESS_FFPROBE` ou le `PATH` ; des chemins explicites sont
   acceptés via `open_with_tools`. Les erreurs sont typées : `DecoderNotFound`
   (binaire absent), `DecodeFailed` (fichier invalide, flux absent, ffmpeg en
   erreur), `InvalidSync`.
2. La synchronisation est un modèle pur et testable sans ffmpeg : `VideoSync`
   convertit un temps audio (secondes) ou un nombre de trames audio à un taux
   donné en index d'image vidéo selon `fps` et un offset en secondes, avec une
   tolérance ≤ 1 frame et validation des paramètres. `SynchronizedVideo<D>`
   pilote un `VideoDecoder` séquentiel en avançant jusqu'à l'image attendue pour
   un temps audio donné (lecture séquentielle : pas de seek arrière).
3. Le rendu écran n'est pas remplacé : l'UI `eframe`/Glow (OpenGL) continue
   d'afficher les images en textures GPU. Le décodage fournit uniquement des
   `VideoFrame` CPU ; aucun backend Vulkan/DirectX n'est ajouté et `GpuBackend`
   reste inchangé.
4. Aucune dépendance Rust ni crate FFmpeg n'est ajoutée : pas de modification de
   `Cargo.toml`/`Cargo.lock`. Les binaires `ffmpeg`/`ffprobe` sont optionnels,
   non liés et non distribués avec Seamless ; l'utilisateur les installe
   séparément. Leur licence (LGPL/GPL selon le build et les codecs activés, par
   exemple le build Gyan GPL) s'applique à ces binaires externes, pas au code du
   projet. L'absence des binaires désactive simplement le décodage réel (erreur
   `DecoderNotFound` ou test d'intégration ignoré proprement).
5. `tests/video_decode.rs` génère si disponible une courte vidéo `testsrc`
   64×48 dans les quatre conteneurs, décode au moins deux images réelles de
   dimensions correctes et de contenu différent, et couvre la synchronisation,
   le fichier invalide et le binaire absent. Sans `ffmpeg`/`ffprobe`, les tests
   concernés affichent un message et retournent sans échouer.

## Conséquences

- Décodage réel MP4/MKV/AVI/MOV possible sans nouvelle dépendance Rust, avec
  feature `video` existante.
- Limites assumées : fps variable (VFR) non géré (cadence constante supposée
  pour `VideoSync`), piste audio non décodée (`-an`), pas de seek aléatoire,
  dimensionnement native sans redimensionnement, pas de validation GPU réelle ni
  de mesure de latence sur matériel dans la CI.
- Validations restant manuelles : rendu GPU effectif à l'écran et synchronisation
  visible mesurée à ±1 frame sur matériel (`[ ]`), lecture de fichiers réels
  utilisateur avec les binaires installés (`[ ]`).
