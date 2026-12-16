# Phase 2 — points à vérifier et choses à modifier

> État au 2026-12-16, après le commit `9767ecf` (CI `49856233970` verte).
> Ce fichier recense ce qui **ne peut pas être validé ici** (matériel, écoute, corpus)
> et les **limites/améliorations connues** du code Phase 2. Aucun de ces points ne doit
> être coché sans preuve.

## 1. Validations impossibles sans matériel ou corpus

- [ ] **Écoute réelle du Key Lock / pitch** à ±20 % : le test FFT synthétique à 440 Hz
  passe, mais la qualité subjective (voix, transitoires, basses) n'est pas vérifiée.
- [ ] **Écoute réelle du brake/start** : rampe linéaire testée unitairement, mais fluidité et absence de clic sur musique réelle non vérifiées.
- [ ] **Dérive de sync audible < 1 ms sur 60 s** sur deux decks réels et deux cartes/backend.
- [ ] **Latence réelle** du worker Signalsmith et latence totale de sortie ; affichage UI
  de `input_latency`/`output_latency` à brancher après mesure.
- [ ] **Zéro xrun sur 10 min** avec le time-stretch actif (Phase 1 + Phase 2).
- [ ] **60 FPS** de l'UI avec le time-stretch et le sync actifs.
- [ ] **ASIO/JACK** avec workers de stretch (non compilés par la CI).
- [ ] **Corpus réel de 10 morceaux** pour le BPM/tonalité (Phase 1) et pour vérifier le
  beatgrid sur des morceaux réels.
- [ ] **Scratch matériel** (geste utilisateur, analyse spectrale des clics sur signal réel).
- [ ] **Persistance des hot cues** entre deux redémarrages (Phase 3, SQLite).
- [ ] **Scratch/Cue/Seek** sur tous les formats et périphériques.

## 2. Limites/améliorations techniques connues

- [x] **Ring de sortie du stretch** : réduit de 32 768 à 8 192 échantillons (≈85 ms à 48 kHz) ; la marge anti-underrun réelle reste à mesurer (voir validations matérielles).
- [ ] **Sync phase** : le calcul UI utilise `position_frames()` du worker (position source),
  sans compensation de la latence audible (ring + Signalsmith). Le critère < 1 ms/60 s
  n'est donc pas garanti ; mesurer et corriger la phase au niveau de la sortie.
- [ ] **Master deck** : sélection manuelle/automatique à exposer côté UI/moteur ; le master
  actuel est déduit des cases de sync.
- [x] **Brake/Start configurable** : rampe de vitesse dans le worker (`RateRamp`), sliders UI 50–2 000 ms, bouton Stop avec freinage et retrait du consumer après freinage ; validé par tests unitaires, à écouter sur matériel réel (MT-P2-04).
- [ ] **Scratch** : historique arrière seulement (offset positif saturé), reprise avec seek
  dont le ring du décodeur n'est pas vidé (anciens échantillons brièvement audibles).
- [ ] **Seek décodeur** : le ring source n'est pas vidé après `format.seek` ; un flush
  propre ou un marqueur de génération serait nécessaire.
- [ ] **Analyse** : beatgrid commence à 0 ; pas de premier onset (`first_beat_seconds`)
  ni d'édition (décalage, ancres, tap tempo).
- [ ] **Pads** : 8 hot cues, loops auto 1/32→32, loop manuel In/Out, Loop Roll, Beat Jump
  ±1/2/4/8/16, Slip (Flux), Slicer 8 tranches — non implémentés.
- [ ] **`EngineCommand::SetTrackInfo/SetSync`** et master côté moteur — non implémentés
  (sync géré dans l'UI pour l'instant).
- [ ] **Allocation dans le callback** : étendre le test `no_alloc` au chemin avec deck
  stretché branché.
- [ ] **Revue `code-reviewer`** du commit `9767ecf` non faite ; plan
  `docs/superpowers/plans/2026-12-15-phase-2-time-stretch-sync.md` non coché.
- [ ] **Tests manquants** : premier beat/onset, analyse spectrale du scratch,
  sync deux decks simulés avec latence.
- [ ] **Build Signalsmith** : `libclang` et compilateur C++ requis (documenté dans
  `README.md`/`ADR-009`) ; vérifier que la CI Windows/macOS le fournit bien (la CI du
  commit `9767ecf` est verte, donc à conserver comme référence).

## 3. Rappel Phase 1 (reporté)

Les validations matérielles Phase 1 restent dans `docs/manual-tests.md`, section
**« Reportés — validations matérielles de la Phase 1 »** : MT-P1-02, MT-P1-03,
MT-P1-05, MT-P1-06, MT-P1-07, MT-P1-08.
