# Design — Phase 2, tranche 1 : time-stretch, Key Lock et Sync

- **Date** : 2026-12-15
- **Statut** : proposition, à valider avant plan/code
- **Périmètre** : SPEC-V2 §2.1 et §2.2 (time-stretch, pitch, Key Lock, brake/start, scratch, sync tempo/phase, master deck)
- **Hors périmètre de cette tranche** : pads, hot cues, loops, beatgrid éditable, base SQLite (tranches suivantes de la Phase 2)

## 1. Intention

Un DJ doit pouvoir accélérer ou ralentir une piste sans transformer la voix en dessin animé (Key Lock), jouer sur le pitch comme sur une platine vinyle quand le Key Lock est coupé, freiner/démarrer une piste, scratcher, et aligner deux morceaux au beat près sans dérive audible.

## 2. Objectifs

1. Lire les deux decks à un taux variable de **0,5× à 2,0×** (pitch ±12 demi-tons).
2. **Key Lock ON** : le tempo change, la hauteur reste inchangée (< 5 cents sur ±20 %).
3. **Key Lock OFF** : le pitch suit la vitesse, comme un vinyle.
4. **Brake/Start** : rampe de vitesse configurable (50–2 000 ms), sans clic.
5. **Scratch** : interpolation cubique sur la source, sans clic audible, avec retour propre au time-stretch.
6. **Sync Tempo + Phase** : un deck maître (manuel ou automatique) impose son tempo et sa phase ; dérive < 1 ms sur 60 s après verrouillage.
7. Aucune allocation, aucun lock, aucune I/O dans le callback audio.

## 3. Non-objectifs

- Pas de hot cues, loops, Loop Roll, Slip, Slicer dans cette tranche.
- Pas d'édition de beatgrid (décalage, ancres, tap tempo) dans cette tranche.
- Pas de persistance SQLite.
- Pas de 4 decks : l'architecture reste à deux decks pour cette tranche ; l'extension est prévue en Phase 3/4.
- Pas de changement du pipeline d'analyse BPM/tonalité existant.

## 4. Anti-objectifs

- Time-stretch exécuté dans le callback audio.
- Allocation ou lock dans le callback, même temporaire.
- Latence qui dérive ou ring qui grossit sans borne.
- Dépendance GPL imposée au projet MIT.
- Sync qui « colle » la phase en changeant brutalement le pitch (clics, pompage).
- UI bloquée par le worker de stretch.

## 5. Décisions déjà prises

- **Moteur** : `signalsmith-stretch` 0.1.3, licence **MIT**, approuvé par l'utilisateur le 2026-12-15. RubberBand est écarté : sa crate est GPL-2.0-or-later, incompatible avec la licence MIT de Seamless sans relicenciement ou licence commerciale. Cette déviation à la SPEC sera consignée dans `docs/ADR-009-signalsmith-stretch.md`.
- **Traitement hors callback** : un thread `stretch` par deck, communication par ring buffers lock-free. Le callback ne fait que lire des trames déjà stretchées.
- **Source** : le décodeur existant continue de rééchantillonner au taux du moteur et de pousser des paires stéréo dans un ring source. Le worker stretch lit ce ring et écrit dans un ring de lecture.
- **Contrôle** : un objet `PlaybackControl` (atomiques) porte le pitch de base, le Key Lock, le brake et la correction de sync. Le worker et le moteur le lisent ; aucune commande bloquante.
- **Phase de sync audible** : les deux workers gardent un ring de lecture à remplissage cible fixe et un bloc de taille identique. La phase relative à la sortie est donc la même que celle des workers, à une latence constante près ; le PLL compare les phases des workers, ce qui revient à comparer les phases audibles tant que les deux rings ont le même remplissage. Un test vérifie l'écart de phase avec des remplissages identiques et un test documente la tolérance si un ring dérive.
- **Correcteur de sync** : PLL **proportionnel + intégral** (PI), avec intégrale bornée à ±2 % et remise à zéro à la désactivation. Un simple proportionnel ne corrigerait pas une erreur résiduelle de BPM (0,5 BPM d'erreur = plusieurs ms de dérive par minute).
- **Tempo du maître** : le tempo effectif du maître inclut son pitch (`master_bpm * master_base_rate`). Le follower synchronisé ignore son propre pitch fader ; le maître reste maître de son pitch.
- **Premier beat** : `first_beat_seconds` provient du premier onset significatif calculé par l'analyseur ; à défaut, 0. L'édition manuelle (décalage, ancres, tap tempo) reste dans la tranche 2.4.
- **Scratch** : historique borné de 3 s de trames source dans le worker. Au relâchement, le worker demande un seek au décodeur à la position scratchée, réinitialise Signalsmith, puis crossfade de 10 ms vers le stretch. Un court warm-up est accepté et documenté.

## 6. Architecture

```text
fichier
  └─ décodeur (thread existant, taux moteur)
       └─ ring source (paires stéréo, ~2 s)
            └─ worker stretch (thread dédié)
                 ├─ mode SIGNALSMITH : process(input N×rate, output N)
                 └─ mode SCRATCH : interpolation cubique sur la source
                      └─ ring lecture (paires stéréo, ~200 ms)
                           └─ Deck::render (callback audio, 1:1)
                                └─ engine (EQ, filtre, crossfader, limiteurs)
```

### 6.1 `PlaybackControl` (module `deck`, pur, testable)

Champs atomiques :

- `base_rate` : taux demandé par le pitch fader (`2^(semitones/12)`).
- `key_lock` : booléen.
- `sync_correction` : correction relative ajoutée par le moteur (±2 % max).
- `sync_enabled` : booléen.
- `current_rate` : taux réellement appliqué, publié par le worker.
- `brake_ms`, `start_ms` : durées de rampe.
- `scratch` : booléen (mode scratch).
- `position_frames` : position source consommée, publiée par le worker.

`PlaybackControl` ne dépend ni de cpal ni de Signalsmith ; il est testable sans audio.

### 6.2 Worker stretch

- `Stretch::preset_default(2, sample_rate)` ou `Stretch::new(2, 512, 128)`.
- Tampons préalloués : entrée max `MAX_INPUT_FRAMES * 2`, sortie `BLOCK_FRAMES * 2`.
- Pour chaque bloc :
  1. Lire `base_rate`, `sync_correction`, `key_lock`, `scratch`, `brake`.
  2. Calculer `target_rate = base_rate * (1 + sync_correction)` et appliquer la rampe brake/start.
  3. Si `scratch` : produire `BLOCK_FRAMES` par interpolation cubique depuis le ring source.
     Sinon : consommer `round(BLOCK_FRAMES * target_rate)` trames source et appeler
     `Stretch::process(input, output)` avec `output = BLOCK_FRAMES`.
  4. `set_transpose_factor(if key_lock { 1.0 } else { target_rate })`.
  5. Publier `current_rate` et `position_frames`.
  6. Écrire les trames dans le ring de lecture (attente si plein, hors callback).
- Changement de mode scratch ↔ stretch : crossfade de 5 ms pour éviter le clic.
- Arrêt : drapeau atomique, réveil du thread, `join` hors callback.

### 6.3 Deck et sync

`Deck` gagne :

- `bpm`, `first_beat_seconds` (renseignés par l'analyse).
- `beat_phase` accumulée par bloc : `phase += frames * current_rate * bpm / (60 * sample_rate)`.
- `set_track_info`, `beat_phase`, `playback_rate`.

Le moteur :

- Choisit un **master** : manuel (`master_deck`) ou automatique (premier deck en lecture avec BPM).
- Pour le follower : `base_rate = master_bpm / follower_bpm`.
- Calcule l'erreur de phase (wrappée sur [-0,5 ; 0,5] beat) et applique une correction
  PI bornée à ±2 % : `correction = clamp(kp * error + ki * integral, -0.02, 0.02)`,
  avec anti-windup et remise à zéro à la désactivation. L'intégrale absorbe les erreurs
  résiduelles de BPM (tolérance d'analyse ±0,5 BPM).
- Le tempo de base du follower est `master_bpm * master_base_rate / follower_bpm` ;
  le pitch fader du follower est ignoré tant que le sync est actif, celui du maître
  reste actif.
- Aucun seek brutal : l'alignement se fait par variation de vitesse. Si l'écart initial
  dépasse un demi-beat, le follower est d'abord rapproché par une correction maximale
  pendant quelques blocs, puis le PLL se verrouille.
- `Sync Tempo` seul : applique le ratio de BPM sans corriger la phase.
- `Sync Phase` : active le PLL.

### 6.4 Brake/Start

- `brake_ms` et `start_ms` sont des durées en millisecondes.
- Le worker interpole linéairement `current_rate` vers 0 (brake) ou vers `target_rate` (start).
- Le brake ne met pas le deck en pause : à la fin, le moteur reçoit l'état `Paused` par
  une commande UI (ou le worker signale `rate = 0`).
- Valeurs par défaut : brake 250 ms, start 50 ms ; bornes 50–2 000 ms.

### 6.5 Scratch

- Mode `scratch` : le worker ne passe pas par Signalsmith.
- Historique circulaire préalloué de 3 s de trames source, alimenté en continu par le
  worker ; lecture avec interpolation cubique de Catmull-Rom sur 4 trames, y compris
  en arrière.
- Le taux de scratch est piloté par `base_rate` (le geste UI), avec une rampe courte
  pour éviter les sauts.
- Au relâchement : position cible = position source scratchée ; le worker publie une
  demande de seek dans `PlaybackControl` ; le thread décodeur appelle `format.seek`,
  vide son ring et reprend ; le worker réinitialise Signalsmith, pré-remplit sa
  latence, puis crossfade 10 ms vers le stretch.
- Crossfade 5 ms entre scratch et stretch pendant le geste ; 10 ms à la reprise.
- Le scratch est prioritaire sur le sync : le sync est suspendu pendant le geste et
  reprend après le seek/reverrouillage.

## 7. Contraintes

- Callback audio : aucune allocation, aucun lock, aucune I/O, aucun log.
- Tous les buffers sont alloués au démarrage du worker.
- La latence ajoutée par le worker doit rester bornée et affichée dans l'UI
  (`input_latency + output_latency` de Signalsmith, en ms).
- Le worker ne doit jamais bloquer le callback : si le ring de lecture est vide,
  le Deck compte un underrun et sort du silence.
- Le décodeur ne doit pas être bloqué par un ring source plein : il attend avec
  `park_timeout` hors callback (pattern existant).
- La qualité doit être vérifiée par des tests synthétiques : sinusoïde, clicks,
  mesure de fréquence dominante par FFT, mesure de discontinuité/énergie haute fréquence.
- La licence du projet reste MIT ; aucune dépendance GPL.

## 8. Tests prévus

### Unitaires purs

- Conversion pitch ↔ taux (`±12` demi-tons = `0.5..2.0`).
- Rampe brake/start : durée respectée, pas de dépassement.
- Phase de beat : accumulation correcte sur 60 s simulées.
- PLL PI de sync : deux BPM différents, erreur résiduelle de BPM injectée, convergence,
  erreur < 1 ms sur 60 s et intégrale bornée.
- Master manuel/auto, tempo effectif du maître avec pitch, pitch follower ignoré.
- Premier beat : onset significatif, fallback 0.
- Scratch : historique 3 s, lecture arrière, demande de seek, crossfade.

### Intégration audio

- `signalsmith-stretch` : sinusoïde 440 Hz, ratio 128→140, FFT : fréquence dominante
  à 440 Hz ± 5 cents.
- Key Lock OFF : ratio 1,1 → fréquence attendue 484 Hz ± 5 cents.
- Scratch : changement de vitesse, détection de discontinuité et d'énergie haute
  fréquence sous seuil.
- Sync : deux decks simulés, 60 s, écart de beat < 1 ms.
- Aucun underrun sur 60 s de lecture synthétique avec ring prérempli.
- `no_alloc` étendu : callback avec deck time-stretché, aucun alloc/dealloc.

### CI

- Tests unitaires et intégration sur les 3 OS.
- Sanitizers `--features audio` (le worker et Signalsmith sont compilés).
- Miri reste sur les modules purs (`deck`, `dsp::biquad`) ; Signalsmith est du C++ non
  supporté par Miri.
- Coverage : le code testable de `deck`/`dsp` reste ≥ 60 %.

## 9. Risques et limites

- **Licence** : Signalsmith est MIT, mais embarque du C++ ; vérifier la compilation
  Windows/macOS/Linux en CI. Si le build C++ pose problème, fallback : worker de
  resampling simple pour le pitch, Key Lock désactivé explicitement (pas de fausse
  promesse).
- **Latence** : Signalsmith ajoute une latence de traitement (ordre de quelques ms à
  quelques dizaines de ms). Elle doit être mesurée et affichée ; le critère Phase 2 ne
  fixe pas de latence chiffrée pour le time-stretch.
- **Qualité** : le time-stretch peut créer des artefacts sur les transitoires ; les tests
  spectraux ne remplacent pas une écoute humaine.
- **Sync** : le PLL dépend de la précision des BPM analysés ; un BPM faux ne peut pas
  être corrigé par le sync. Le beatgrid initial reste non éditable dans cette tranche.
- **Scratch** : l'interpolation cubique sur une source déjà rééchantillonnée peut
  créer des artefacts ; le crossfade limite les clics mais ne garantit pas un rendu
  « vinyle » parfait.

## 10. Ce qui reste au builder

- Choisir `Stretch::preset_default` ou `Stretch::new` selon les mesures de latence et
  de qualité.
- Fixer `BLOCK_FRAMES` (proposition 512) et la taille des rings après mesure.
- Choisir le gain `kp` du PLL et le seuil de verrouillage.
- Décider si le brake met le deck en pause automatiquement ou seulement à 0×.
- Ajouter les contrôles UI (pitch, Key Lock, Sync, master, brake/start) et les libellés.
- Écrire l'ADR-009 et le plan d'implémentation.
