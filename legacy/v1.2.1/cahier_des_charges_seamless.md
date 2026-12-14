# Cahier des Charges Technique et Fonctionnel – Seamless (v1.2.1)

## 1. Vue d'ensemble du Projet

### 1.1 Objectif

Développer une application desktop cross-platform (Linux / Windows) permettant d'assurer la gestion musicale autonome d'une soirée (Seamless). Le logiciel doit permettre d'importer une bibliothèque de morceaux, d'enchaîner des transitions fluides sans aucun silence, de gérer dynamiquement la file d'attente (ajout à chaud, téléchargement YouTube), et de baisser le son à la volée pour les prises de parole.

### 1.2 Environnement de Développement & Tests Local

- Dossier de travail du projet : racine du dépôt (clone local).
- Dossier de musiques de test : dossier local au choix, configurable via `SEAMLESS_MUSIC_DIR` (ou `--music-dir`).

### 1.3 Public Cible et Contexte

Utilisation lors d'événements/soirées privées. L'application doit fonctionner en local (hors-ligne pour la lecture), être très stable, consommer peu de ressources et proposer une interface épurée et réactive.

## 2. Spécifications Techniques & OS

- **Plateformes cibles** :
  - Principale : Linux (Zorin OS / Ubuntu / Debian-based).
  - Secondaire : Windows 10 / 11.
  - Optionnel (Mac OS) : Code portable (Python) sans dev spécifique.
- **Architecture** :
  - Backend Python 3.12 (FastAPI local + vanilla HTML/JS) — moteur audio via ffmpeg (pipes PCM) + sounddevice + numpy.
  - Gestion vidéo/audio web : intégration du binaire yt-dlp en local.
- **Mode de fonctionnement** : 100 % local pour la partie DJ/Lecture (hors-ligne, sauf téléchargement YouTube).

## 3. Fonctionnalités Détaillées

### 3.1 Indexation et Importation

- Source des fichiers : dossier local (configurable via `SEAMLESS_MUSIC_DIR` / `--music-dir`) + glisser-déposer de fichiers audio (MP3, WAV, FLAC, AAC, M4A, OGG).
- **Banque / Réserve (Panier de musiques)** : toutes les musiques importées ou téléchargées arrivent dans cette réserve globale.
- Scan des métadonnées basiques (Titre, Artiste, Durée) via ffprobe.

### 3.2 Moteur Seamless et Transitions (Règle d'Or : Zéro Silence)

**Version 1 (Cible immédiate) : Crossfade Intelligent & Silence Stripping**

- **Buffer & Préchargement dynamique** : ne précharger et n'analyser que les 3 à 4 pistes suivantes dans la file (pas toute la soirée en RAM d'un coup).
- **Détection et Suppression des Silences (Trim Silent Cue)** :
  - Analyse amplitude/RMS pour repérer le « début réel » (Cue-In) et la « fin réelle » (Cue-Out) du signal sonore.
  - Règle absolue : ne jamais lire le silence en fin de morceau. La transition s'amorce dès que le niveau sonore repasse sous le seuil critique (ex : −35 dBFS).
- **Fondu Croisé (Crossfade) Adaptatif** : fondu enchaîné réglable (4 à 8 secondes), déclenché automatiquement au point Cue-Out.

**Version 2 (Évolution future — hors périmètre v1.1)** : Beatmatching & Tempo Sync (détection BPM, alignement de phase, time-stretching).

**Contrôles de lecture** : PLAY, PAUSE, SKIP (force la transition immédiate vers la piste suivante).

### 3.3 Module de Téléchargement Direct (yt-dlp)

- Interface : champ d'URL YouTube / YT Music + bouton de validation.
- Traitement en tâche de fond : téléchargement de l'audio haute qualité.
- Destination : envoi direct dans la Banque / Panier de musiques (panneau droit, dossier `downloads/` du projet).
- Notification visuelle discrète quand le titre est prêt.

### 3.4 Gestion de la File d'Attente (Queue Live)

- Réorganisation dynamique : glisser-déposer depuis la Banque vers la file, ou réorganisation directe dans la file.
- Ordre de passage clair (Piste 1 en cours, Piste 2 à suivre, etc.).
- Option clic droit : « Placer en piste suivante » (priorité absolue).

### 3.5 Mode Micro / Ducking (ESPACE)

- Appui (ou maintien) sur ESPACE = mode Talkover : baisse instantanée du volume master (ex : 20-30 %) avec rampe douce (~100 ms).
- Nouvel appui sur ESPACE = rétablissement à 100 %.
- Pas d'entrée micro capturée par le logiciel (micro géré externe/système).

### 3.6 Sécurité & Persistance (Auto-Save / Crash Recovery)

- Sauvegarde automatique permanente de l'état (piste en cours, position de lecture en secondes, file d'attente ordonnée).
- Au relancement après crash/coupure : proposition « Reprendre la soirée au même endroit ».

## 4. Architecture de l'Interface Utilisateur (UI)

Deux colonnes principales + barre inférieure :

```
+------------------------------------+------------------------------------+
| COLONNE GAUCHE : FILE D'ATTENTE    | COLONNE DROITE : PANIER / BANQUE   |
| (Live Playlist / Prochains titres) | (Musiques locales + Téléchargées)  |
|                                    |                                    |
| [NOW PLAYING] Title 1 - Artist     | [ Zone de recherche / Input URL ]  |
| ---------------------------------- | [ Bouton Download YT ]             |
| 1. Title 2 (Prochain)              | ---------------------------------- |
| 2. Title 3                         | - Track A.mp3                      |
| 3. Title 4                         | - Downloaded_Song.mp3              |
| (Glisser-déposer pour ordonner)    | (Glisser vers la gauche pour ajouter)|
+------------------------------------+------------------------------------+
| BARRE INFÉRIEURE : LECTEUR & CONTROLES MASTER                           |
| [PLAY/PAUSE] [SKIP] | Progress Bar (Waveform) | Volume | [DUCKING]      |
+-------------------------------------------------------------------------+
```

## 5. Exigences Non-Fonctionnelles

- **Stabilité** : tolérance zéro aux crashs en lecture. Fichier corrompu → saut automatique à la piste suivante + alerte visuelle discrète.
- **Ressources** : faible consommation CPU/RAM (laptop standard Linux/Windows).
- **Packaging** : Linux → `.AppImage`/`.deb` ; Windows → `.exe` portable/installateur. *(v1 : lanceur `lancer.sh` + raccourci .desktop ; packaging binaire en suivi.)*

## 6. Déroulement Agent (réalisé)

Phases exécutées dans l'ordre : Audio Engine → File & Persistance → Downloader → UI → Intégration & Vérification.

## 7. v1.2 — Critères d'acceptation

Version **1.2.1**. Base de vérification : `~/.venvs/autodj/bin/python -m pytest tests -q` → **138 tests verts** sous Linux ; **136** hors Linux (2 cas ALSA désélectionnés via `-k "not alsa"`).

### 7.1 Beat sync

- [ ] `settings.beat_sync` existe, défaut `True`, persisté dans `state.json`.
- [ ] Bouton **BEAT SYNC** dans la platine, état visuel reflétant `playing.sync`.
- [ ] L'entrante est étirée par `atempo` ffmpeg et **reste étirée** après promotion.
- [ ] BPM effectif exposé = BPM source × atempo, cohérent avec l'affichage.
- [ ] Repli crossfade classique, sans erreur ni silence, si : écart BPM > 8 %, BPM non détecté, confiance < 0,25, ou beat sync désactivé.
- [ ] Aucun plantage si `ffmpeg` refuse l'`atempo` (repli, pas d'exception remontée).

### 7.2 Dossiers virtuels

- [ ] Créer un dossier, le renommer, le supprimer (les pistes repassent dans « Général »).
- [ ] Assigner / désassigner une piste ; une piste peut n'appartenir qu'à un dossier.
- [ ] **Aucun fichier déplacé, renommé ou supprimé** sur le disque après ces opérations.
- [ ] `data/library.json` rechargeable au boot ; ids stables après renommage.
- [ ] Fichier absent (orphelin) exclu des vues, métadonnées conservées et restaurées au retour du fichier.
- [ ] Retrait d'une banque → purge des seules entrées de cette banque.

### 7.3 Auto-refill

- [ ] Mode `all` : comportement historique conservé (toute la banque éligible).
- [ ] Mode `folders` : seules les pistes des dossiers auto-refill sont proposées.
- [ ] Mode `files` : seules les pistes marquées au niveau fichier sont proposées.
- [ ] Override par fichier `hériter` / `activer` / `désactiver` respecté dans les 3 modes.
- [ ] Pistes corrompues ou absentes jamais proposées.
- [ ] Anti-doublon, espacement artiste, historique et contraintes beatmatch respectés.
- [ ] Le refill n'ajoute qu'en fin de file et n'interrompt jamais la lecture.
- [ ] `auto_eligible` dans `/api/state` correspond au nombre réellement proposable.

### 7.4 Pré-analyse non bloquante

- [ ] Thread **daemon** : l'analyse ne bloque ni la lecture, ni `/api/state`, ni une requête HTTP.
- [ ] Piste courante + 4 prochaines pré-analysées ; BPM disponible avant l'enchaînement.
- [ ] Cache RAM + `data/beats.json` : pas de ré-analyse au redémarrage.
- [ ] Analyse en échec → piste marquée, aucune exception visible côté UI, mix continu.

### 7.5 Installation et diagnostic

- [ ] `./lancer.sh` installe seul les dépendances Python au premier lancement, **aucune commande à copier**.
- [ ] `.\lancer.ps1` idem sous Windows.
- [ ] Options reconnues : `--with-asr/--system/--doctor/--repair/--quiet` (`-WithAsr/-System/-Doctor/-Repair/-Quiet`).
- [ ] `--doctor` produit un diagnostic lisible : code **0** si tout est OK, **1** si un élément indispensable manque (les codes 2-6 concernent `setup`).
- [ ] Journal d'installation écrit dans `data/install.log`.
- [ ] `faster-whisper` **optionnel** (~200 Mo), jamais requis pour la lecture ; son absence ne casse rien.

### 7.6 Rétrocompatibilité

- [ ] `state.json` sans `mode` → `all` ; sans `beat_sync` → `True`.
- [ ] Sans `library.json` → dossier **« Général »** créé, pistes rattachées.
- [ ] Aucune perte de données : banque, file, historique, cues et positions survivent à la mise à jour.
- [ ] Une config v1.1 démarre sans migration manuelle ni message d'erreur.

### 7.7 Tests et non-régression

- [ ] **138 tests verts** sous Linux ; **136** hors Linux (ALSA exclu).
- [ ] Silence-skipping (piste silencieuse/corrompue sautée) toujours fonctionnel.
- [ ] Ducking (clé ESPACE) toujours fonctionnel.
- [ ] Gestion de file (ajout, réordonnancement, vidage, insertion après le titre courant) inchangée.
- [ ] Historique et anti-doublon inchangés.
- [ ] Audition (`/api/preview`), reprise de soirée et import toujours opérationnels.
- [ ] **Aucune nouvelle dépendance runtime** ; `librosa` toujours interdit.

## 8. v1.2.1 — Corrections

- [ ] Import local rangé dans le dossier virtuel affiché (`?folder=`), doublons byte-identiques compris ; « Tous » → Général.
- [ ] « Vider imports » en dossier : supprime tous les imports du dossier affiché, laisse les autres dossiers intacts ; la musique perso (hors `downloads/`) est conservée et comptée dans `kept`.
- [ ] « Vider imports » sur « Tous » : vide tout `downloads/` (comportement historique).
- [ ] Beat sync audible : départ sur les downbeats, fondu limité à 2 mesures, attaque de l'entrante en 30 ms, le kick empiète sur la fin de la sortante ; repli crossfade classique inchangé.
- [ ] Aucune régression : silence-skipping, ducking, file, historique, audition, reprise.
- [ ] 138 tests verts Linux / 136 hors Linux.
