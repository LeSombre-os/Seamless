# Mode DJ automatique (« Auto-DJ ») — Conception et implémentation

**Statut :** implémenté localement et couvert par tests automatisés (cœur `src/library/auto_dj.rs`, exécuteur `src/ui/auto_dj.rs`, intégration `src/ui/app.rs`, persistance SQLite, 42 tests verts) ; validations matérielles, écoute réelle et session club de 30 minutes restant `[ ]`.
**Périmètre :** branche `V2`, feature par défaut `app` (audio + UI + bibliothèque + phase 6).
**Contraintes :** aucune nouvelle dépendance externe, aucun changement du callback audio, limiteur brickwall master toujours dernier étage, documentation et identifiants conformes à `AGENTS.md`.

Ce document décrit l'implémentation d'un mode **Auto-DJ** permettant au DJ de s'éloigner de la table : Seamless enchaîne seul les morceaux d'une file (crate, playlist, file d'attente ou historique), choisit la transition, cale le tempo et la phase, et rend immédiatement la main au moindre geste de reprise.

---

## 1. Objectif et non-objectifs

### 1.1 Objectif

- Lire une file de morceaux issue de la bibliothèque locale (crate, playlist manuelle ou smart, file d'attente, historique récent) et enchaîner automatiquement chaque morceau jusqu'à la fin du set ou de la file.
- Choisir le morceau suivant selon BPM, tonalité Camelot, énergie, durée, historique et règles anti-répétition.
- Choisir et exécuter une transition (`Fade`, `Cut`, `TempoMatch`) avec points d'entrée/sortie calés sur la beatgrid, hot cues, fondu au crossfader, éventuel échange de basses, et synchronisation tempo + phase quand c'est possible.
- Précharger et analyser le morceau suivant **avant** la transition pour ne jamais couper la musique.
- Permettre une reprise manuelle immédiate, une pause, un fondu d'urgence et une désactivation propre, sans jamais laisser l'automatisme lutter contre l'utilisateur.
- Fonctionner avec ou sans beatgrid/analyse, avec des morceaux courts, calmes ou longs, et survivre à un fichier illisible ou supprimé.

### 1.2 Non-objectifs

- Pas de génération musicale, pas de stems IA, pas de séparation Demucs, pas de VST3/AU.
- Pas de sélection cloud/YouTube Music en cours de set (la file est construite à partir de pistes déjà importées et accessibles localement ; si une piste YouTube n'est pas en cache ou n'est pas lisible, elle est traitée comme illisible, sans contournement DRM/CGU).
- Pas de remplacement du mode manuel : hors activation, aucun comportement existant ne change.
- Pas de nouvelle dépendance Cargo (donc pas de `serde` dérivé : sérialisation manuelle via `serde_json::Value`, comme le reste de `library`).
- Pas de nouvelle commande moteur ni de logique dans le callback audio : l'Auto-DJ est un orchestrateur hors callback qui écrit les mêmes atomiques et envoie les mêmes `EngineCommand` que l'UI.
- Pas de garantie « set sans surveillance » (voir §8) : la reprise manuelle et le fondu d'urgence sont des filets de sécurité, pas une certification d'exploitation en autonomie.

### 1.3 Existant réutilisable et manques

| Brique | Existant | Manque |
| --- | --- | --- |
| Sélection | `library/automix.rs` : `camelot_neighbors`, `camelot_compatible`, `suggest_tracks` (BPM ±3 %, clé compatible, score), `TrackSuggestion` | Sélection dans une file ordonnée ou un pool, anti-répétition, double/halftime, énergie, durée, tolérance BPM paramétrable, fallback quand aucun candidat ne passe |
| Plan | `plan_automix(tracks, TransitionMode, fade_seconds)` → `AutomixPlan` (`AutomixTransition { from, to, mode, duration_seconds, tempo_ratio }`) | Points d'entrée/sortie, durée quantifiée sur les temps, mode `Auto`, variantes courtes/calmes, plan exécutable |
| Sync | `deck/sync.rs` : `phase_error`, `sync_deck_pair`, `SyncController` (PI 0,4 / 0,05, borne ±2 %) ; `ui/app.rs::apply_tempo_sync` (pitch ±12 demi-tons, `BeatGrid::phase_at`, position audible) ; `EngineCommand::{SetTrackInfo, SetSync}` | Activation/désactivation automatique des flags de sync, alignement de phase par seek avant fondu, critère de verrouillage et timeout, restauration des réglages manuels |
| Lecture | `EngineHandle` : crossfader, volumes deck/master, EQ, filtre, effets, play/pause/stop/brake/seek, `decks` A–D ; `DeckUi` : `load_deck`, décodeur + worker stretch, `PlaybackControl` (seek handshake, pitch, sync, boucle, brake/start) | Orchestration : préchargement sur le deck inactif, rampes de fondu, finalisation, gestion des échecs de chargement |
| Bibliothèque | SQLite (`tracks`, `crates`, `playlists`, `history`, `settings`), `record_history`, `recent_history`, `load_beatgrid`, `load_hot_cues`, crates/playlists/smart rules | `record_history` n'est appelé nulle part dans l'UI ; accès générique à `settings` (`get_setting`/`set_setting`) absent ; aucune notion de « file d'attente » |
| UI | Panneau Bibliothèque, bouton « Automix 5 » qui appelle seulement `plan_automix` et affiche un statut ; vu-mètres, panneau Diagnostics, thème | Panneau Auto-DJ, état/prochain morceau/compte à rebours, raccourcis clavier, actions MIDI |
| Sécurité / observabilité | Limiteur brickwall toujours dernier (`Engine::render`), `AudioSnapshot::capture`, `DiagnosticsMonitor`, `RecordingSession`, `.cue` | Statistiques Auto-DJ (transitions, sauts, échecs), fondu d'urgence, reprise manuelle |

---

## 2. Expérience utilisateur

### 2.1 Panneau Auto-DJ

Nouveau rack repliable « Auto-DJ » dans `SeamlessApp::racks` (à côté de Bibliothèque), et pastille compacte dans la barre supérieure quand le mode est actif (`AUTO-DJ · Lecture · suivant : …`).

Contenu du panneau :

1. **Source** : sélecteur `Crate` / `Playlist` / `File d'attente` / `Historique récent` + choix de l'élément (liste des crates/playlists existants, limite d'historique par défaut 20). La file est affichée (titre, artiste, BPM, clé, durée) et modifiable par retrait/réordonnancement avant démarrage ; une piste sans fichier lisible est signalée.
2. **Sélection** : `Ordre de la file` (séquentiel) ou `Choix automatique` (scoring sur le pool de la source).
3. **Type de transition** : `Auto` (recommandé), `Fondu`, `Coupe`, `Tempo match` ; durée de fondu cible `1–12 s` (défaut 6 s), bascule « échange de basses » (défaut activé), « forcer la courbe Smooth pendant l'Auto-DJ » (défaut activé).
4. **Set** : durée cible `Illimité` / `30` / `60` / `90` / `120 min` ; « boucler la file » (défaut désactivé) ; énergie cible (`Stable`, ou dérive par morceau `-20…+20`).
5. **Contrôles** : `Démarrer` (désactivé si sortie audio absente ou moins de 2 pistes lisibles), `Pause`, `Reprendre`, `Prendre la main`, `Fondu d'urgence`, `Arrêter`.
6. **État** (voir §2.6) : phase, morceau en cours, morceau suivant + raison du choix, type de transition prévue, compte à rebours avant mix, barre de progression du fondu, erreur de phase de sync en ms, journal des 5 dernières décisions, statistiques de session.

### 2.2 Sources et file

- **Crate / Playlist** : l'ordre est celui de `crate_tracks.position` / `playlist_tracks.position` (`Library::crate_tracks`, `playlist_tracks`). Une playlist smart est évaluée au moment de la construction de la file puis figée (pas de réévaluation en direct).
- **File d'attente** (`Queue`) : liste ordonnée de `track_id` en mémoire, construite depuis la sélection bibliothèque ou depuis une crate/playlist via un bouton « Mettre en file » ; persistée comme les autres sources.
- **Historique récent** : `Library::recent_history(limit)` remis dans l'ordre chronologique (du plus ancien au plus récent), doublons consécutifs retirés ; sert de file ou de mémoire anti-répétition.
- Toute piste dont le fichier est introuvable au démarrage est ignorée avec un avertissement ; les échecs en cours de route sont traités au §4.8.

### 2.3 Durée et type de set

- **Durée cible** : l'Auto-DJ vérifie à chaque changement de morceau si la durée écoulée dépasse la cible ; il termine alors le morceau courant puis lance un fondu de sortie de `fade_seconds` (ou `min(fade_seconds, 8 s)`) vers le silence, sans enchaîner de nouveau titre. Une durée cible n'interrompt jamais un morceau en plein milieu sauf demande explicite de l'utilisateur.
- **Fin de file** : si la durée cible n'est pas atteinte et que la file est épuisée : `Arrêter` (fondu de sortie puis `Idle`) par défaut, ou bouclage si `allow_loop = true` (les `anti_repeat_count` derniers morceaux sont sautés au rebouclage pour éviter de rejouer immédiatement le même enchaînement).
- **Fin de piste isolée** : un morceau sans suivant (file d'un seul élément, set terminé) est terminé par un fondu de sortie sur son volume de deck.

### 2.4 Activation / désactivation

- `Démarrer` passe par `Idle → Preparing` ; le démarrage effectif de la musique se fait sur le deck A (ou B si A occupé par l'utilisateur) après confirmation `deck_playing`.
- `Arrêter` = fondu de sortie propre de `fade_seconds` (ou 3 s si le morceau restant est plus court) puis arrêt des decks et retour `Idle`. Les réglages manuels (crossfader, volumes, EQ, pitch, flags sync) mémorisés au démarrage sont restaurés.
- `Désactiver` (bouton ou raccourci) quand rien ne joue : retour `Idle` immédiat.
- L'Auto-DJ n'utilise que les decks **A et B** (les seuls pris en charge par le crossfader et `sync_deck_pair`) ; C et D restent disponibles pour l'utilisateur.

### 2.5 Contrôles de secours et reprise manuelle

| Contrôle | Effet | Effet sonore |
| --- | --- | --- |
| `Prendre la main` (bouton) / `Échap` | Annule la rampe en cours, cesse toute écriture Auto-DJ, rend le contrôle, restaure pitch/sync/EQ/crossfader mémorisés, passe en `Takeover` | La musique continue sans coupure |
| `Pause` / `Maj+Échap` | Annule la rampe, met les decks A/B en pause (arrêt immédiat ou frein court selon `brake_ms`), gèle l'état en `Paused` | Silence assumé par l'utilisateur |
| `Reprendre` | En `Paused` : relance le deck actif et reprend la phase précédente (`Playing` ou `Preparing`). En `Takeover` : réarme l'Auto-DJ (`Preparing` sur l'état courant) | Reprise du mix |
| `Fondu d'urgence` / `F9` | Rampe de volume des decks audibles vers 0 en `1,5 s` (configurable `500–5 000 ms`), puis `Stop` des decks A/B et `Idle` | Fondu au silence, pas de coupure sèche |
| `Arrêter` (bouton) | `Stop` planifié : fondu de sortie puis `Idle` | Fondu de sortie |
| `Démarrer` | Activation | Démarre le premier morceau |
| Mapping MIDI | Actions `AutoDjToggle`, `AutoDjTakeover`, `AutoDjPauseResume`, `AutoDjEmergency` | Selon action |

- **Latence de reprise** : la décision est traitée au prochain tick UI (≤ 1 tick, soit ~16,7 ms à 60 FPS ; objectif d'acceptation < 50 ms). Aucune commande Auto-DJ n'est émise après le tick de takeover.
- **Conflit avec les contrôles manuels** : pendant l'Auto-DJ, une modification manuelle des sliders crossfader/volume/pitch lus dans l'UI est détectée (comparaison à la dernière valeur écrite par l'Auto-DJ hors rampe active) et déclenche un `UserTakeover` implicite (option par défaut : activée ; voir §9).
- Le raccourci clavier `Échap` n'est actif que si la fenêtre a le focus et que l'Auto-DJ n'est pas en `Idle` ; il ne consomme pas `Échap` dans les champs texte egui (`ctx.wants_keyboard_input()`).

### 2.6 Affichage de l'état et du prochain morceau

- **Pastille d'état** : `Inactif`, `Préparation`, `Lecture`, `Sync`, `Fondu`, `Chargement`, `Pause`, `Reprise manuelle`, `Erreur` (couleurs du thème : cyan, ambre, alerte).
- **Morceau courant** : titre, artiste, deck, BPM effectif, position/durée, source d'analyse (`beatgrid manuelle`, `beatgrid auto`, `BPM seul`, `aucune analyse`).
- **Prochain morceau** : titre, artiste, BPM, delta BPM, clé, score et raison lisible (`BPM -1,2 % · 8A→9A compatible · énergie 62→68`, ou `ordre de la file`), mode et durée de transition prévus, position d'entrée.
- **Compte à rebours** : temps restant avant le début du fondu et barre de progression pendant le fondu ; erreur de phase de sync en ms pendant `Syncing`.
- **Journal** : 5 dernières décisions/événements (sélection, transition, saut pour fichier illisible, prise de main, fondu d'urgence) avec horodatage UI.
- **Erreurs** : message explicite et boutons `Réessayer` / `Arrêter` en état `Error`.

### 2.7 Sécurité

- **Limiteur brickwall master** : inchangé, toujours dernier étage (`Engine::render`, ceiling -0,3 dBFS, look-ahead ≥ 1,5 ms). L'Auto-DJ n'a aucune commande pour le désactiver et ne touche jamais au volume master.
- **Continuité** : le morceau suivant est chargé et calé **avant** le début du fondu ; en mode `Cut`, le deck entrant démarre et le crossfader bascule sur le même bloc avant l'arrêt du sortant (pas de trou d'un bloc).
- **Plafonds** : volumes de deck Auto-DJ bornés à `0,0..1,0` (le volume master reste sous contrôle utilisateur) ; EQ limité aux rampes d'échange de basses ; aucune modification des effets master.
- **Fondu d'urgence** : toujours disponible, y compris en `Error` ou après un `DeckStalled` ; agit sur les volumes de deck (le crossfader seul ne peut pas réduire le gain du côté actif).
- **Abandon de transition** : si le deck entrant n'est plus en lecture (`deck_playing(to) == false`) ou subit un underrun pendant le fondu, la rampe repart vers le sortant en ≤ 300 ms ; si le sortant est lui aussi arrêté, fondu d'urgence.
- **Repli manuel** : après `Takeover`, `Paused` ou `Error`, l'Auto-DJ ne modifie plus aucune atomique ni aucun deck tant que l'utilisateur n'a pas relancé (`Démarrer`/`Reprendre`).

---

## 3. Architecture logicielle proposée

### 3.1 Modules et responsabilités

| Fichier | Feature | Rôle |
| --- | --- | --- |
| `src/library/auto_dj.rs` (nouveau) | `library` | Cœur **pur** : configuration, file, sélection/scoring, planification de transition, machine à états, calcul des rampes, événements/commandes/statuts, persistance (via `Library`). Dépendances : `library::{Library, Track, LibraryError, automix}`, `analysis::{BeatGrid, AnalysisResult}`, `deck::{HotCueBank, sync::{phase_error, SyncController, sync_deck_pair}}`, `serde_json`. **Aucune dépendance à `audio` ni à `ui`** pour rester testable avec `--no-default-features --features library`. |
| `src/ui/auto_dj.rs` (nouveau) | `ui` | **Exécuteur** : `AutoDjRuntime` détenu par `SeamlessApp` ; traduit `AutoDjCommand` en appels `EngineHandle`, `PlaybackControl`, `load_deck`, `library.record_history` ; lit les atomiques (`deck_playing`, `audible_position_frames`, `xruns`, `deck_underruns`, `buffer_frames`) et `AudioSnapshot::capture` ; gère le worker de sélection. |
| `src/ui/app.rs` (modifié) | `ui` | Ajout du champ `auto_dj: AutoDjRuntime`, du panneau `auto_dj_panel`, des variantes `DeckAction::AutoDj*`, de l'appel `self.auto_dj.step(...)` dans `ui()` **avant** `apply_tempo_sync()`, raccourcis clavier, et synchronisation des champs miroirs `DeckUi` (`pitch`, `sync`, `eq_db`, `filter_knob`). |
| `src/library/mod.rs` (modifié) | `library` | Ajout de `get_setting(&self, key: &str) -> Result<Option<String>, LibraryError>` et `set_setting(&mut self, key: &str, value: &str) -> Result<(), LibraryError>` (upsert sur `settings`, aucune migration de schéma). |
| `src/controller/mapping.rs` (modifié, lot UI) | `controllers` | Nouvelles `MappingAction` Auto-DJ + JSON + validation + tests. |
| `docs/manual-tests.md`, `docs/ARCHITECTURE.md`, `docs/roadmap.md` | — | Scénarios MT-AUTODJ, mise à jour de l'architecture et de la roadmap. |

Aucun nouveau crate, aucune modification de `src/audio/engine.rs`, `src/deck/control.rs` ni `src/deck/sync.rs` (réutilisation telle quelle). Une exception acceptable plus tard : un helper `BeatGrid::local_bpm_at(seconds)` si le calage multi-ancres s'avère imprécis (non requis pour le MVP, voir §4.3).

### 3.2 Flux de données et threading

```
Thread UI (egui, ~60 Hz)                          Thread worker « seamless-autodj » (mpsc)
┌─────────────────────────────────────┐           ┌──────────────────────────────────────────┐
│ SeamlessApp::ui()                   │  canal    │ Requête SelectionRequest { config,      │
│  1. auto_dj.collect_observation()   │ ────────▶ │  file, courant, historique }              │
│     (atomics EngineHandle, horloge) │           │  → Library::list/crate/playlist/history   │
│  2. auto_dj.step(obs) → commandes   │ ◀──────── │  → scoring pur, déterministe              │
│  3. apply_auto_dj_commands()        │  mpsc     │  → NextSelection { track_id, score, ... } │
│  4. apply_actions(actions)          │           └──────────────────────────────────────────┘
│  5. apply_tempo_sync() (existant)   │
└──────────────┬──────────────────────┘
               │ atomiques EngineShared + EngineCommand (ring rtrb existant) + PlaybackControl
               ▼
      Callback audio (cpal) : inchangé, aucune allocation/lock/log
```

- **Calcul / planification** : sélection et chargement des métadonnées dans le worker `seamless-autodj` (thread dédié, `std::sync::mpsc`, même patron que `spawn_analysis` dans `app.rs`). Le worker reçoit une `SelectionRequest` et répond `SelectionReady(NextSelection)` ; le résultat est pollué dans `poll_auto_dj()` au début de `ui()`, comme `analysis_rx`. En cas de bibliothèque indisponible, un mode dégradé synchrone (file fournie en mémoire) reste possible ; les tests appellent directement les fonctions pures sans worker.
- **Exécution** : toujours sur le thread UI, via les API existantes (`engine.set_crossfader`, `engine.set_deck_volume`, `engine.set_eq_gain_db`, `engine.set_sync`, `engine.play/pause/stop`, `control.request_seek`, `control.set_pitch_semitones`, `load_deck`). Aucun verrou partagé avec le callback ; le seul état partagé reste `EngineShared` (atomics) et `PlaybackControl` (atomics).
- **Chargement d'un deck** : `load_deck(index, path)` fait le travail lourd (ouverture/format, spawn décodeur + worker stretch). Il reste appelé sur le thread UI au moment du préchargement (comme le chargement manuel actuel). Le worker ne fait que choisir la piste.
- **Ordonnancement dans `SeamlessApp::ui()`** (ordre impératif) :
  1. `self.engine.drain_retired()`, `self.update_analysis()`, `self.poll_library_import()` (existant) ;
  2. `self.poll_auto_dj()` (réponses du worker) ;
  3. `self.auto_dj.step(...)` : traite les événements, calcule les commandes (rampes incluses) et met à jour les flags `decks[i].sync`, `sync_master`, `decks[i].pitch` si nécessaire ;
  4. `self.apply_tempo_sync()` (existant) : le PI de phase utilise les flags posés à l'étape 3 ;
  5. rendu UI (le panneau Auto-DJ lit `auto_dj.status()`) puis `apply_actions(actions)` qui exécute les `DeckAction::AutoDj*` et les commandes moteur différées.

### 3.3 Machine à états

#### Phase

```rust
/// Phase principale du cycle Auto-DJ.
#[derive(Debug, Clone, PartialEq)]
pub enum AutoDjPhase {
    /// Désarmé, aucune écriture.
    Idle,
    /// Chargement/calage du premier morceau (ou reprise après Takeover).
    Preparing,
    /// Un morceau joue seul ; le suivant peut être préchargé (`prepared`).
    Playing,
    /// Calage BPM/phase du deck entrant avant le fondu.
    Syncing,
    /// Fondu en cours (crossfader + volumes + EQ).
    Crossfading,
    /// Choix/chargement du suivant sur le deck inactif ; le morceau courant continue si `now_playing` est Some.
    LoadingNext,
    /// Suspendu par l'utilisateur, decks en pause.
    Paused,
    /// L'utilisateur a repris la main ; plus aucune écriture Auto-DJ.
    Takeover,
    /// Erreur bloquante récupérable (Réessayer) ou non.
    Error,
}
```

État interne (le morceau courant est conservé même en `LoadingNext`, `Paused`, `Takeover`) :

```rust
/// État complet et sérialisable du moteur Auto-DJ (hors horloge).
pub struct AutoDjMachine {
    pub config: AutoDjConfig,
    pub queue: AutoDjQueue,
    pub phase: AutoDjPhase,
    /// Morceau actuellement audible et son deck.
    pub now_playing: Option<NowPlaying>,
    /// Morceau suivant déjà chargé et calé sur l'autre deck.
    pub prepared: Option<PreparedTrack>,
    /// Transition active (plan + progression + rampe).
    pub transition: Option<ActiveTransition>,
    /// Dernière observation de lecture (pour le tick suivant).
    pub last_obs: Option<PlaybackObservation>,
    /// Échecs consécutifs de chargement (remis à zéro après un succès).
    pub load_failures: u8,
    /// Pistes illisibles constatées pendant la session.
    pub unreadable: Vec<i64>,
    pub session: AutoDjSession,
    pub last_error: Option<AutoDjError>,
    /// Réglages manuels mémorisés au démarrage pour restauration.
    pub saved_manual: Option<SavedManualState>,
}
```

#### Transitions d'état

| État courant | Événement | Garde | Action | État suivant |
| --- | --- | --- | --- | --- |
| `Idle` | `Start` | sortie audio active, ≥ 1 piste lisible dans la file | mémorise `SavedManualState`, demande sélection, `Load` sur deck libre (`paused=true`), ensuite seek + play | `Preparing` |
| `Idle` | `Start` | file vide ou sortie absente | `Notify(StartRejected)` | `Error` (non bloquant, récupérable) |
| `Preparing` | `TrackReady { deck, track }` | seek acquitté ou délai dépassé | `RecordHistory`, `Play`, planifie préchargement suivant | `Playing` |
| `Preparing` | `LoadFailed` | `load_failures < 3` | marque `unreadable`, demande candidat suivant | `Preparing` |
| `Preparing` | `LoadFailed` | `load_failures >= 3` | `last_error = AucunePisteLisible` | `Error` |
| `Playing` | `PreloadReady { deck, prepared }` | — | stocke `prepared` | `Playing` |
| `Playing` | `LoadingNext` demandé (début de morceau) | autre deck libre | `SelectNext` (worker) puis `Load { paused: true }` | `LoadingNext` (`now_playing` conservé) |
| `LoadingNext` | `PreloadReady` | transition non urgente | stocke `prepared` | `Playing` |
| `LoadingNext` | `PreloadReady` | `TransitionDue` déjà vrai | prépare transition | `Syncing` ou `Crossfading` |
| `LoadingNext` | `LoadFailed` | tentatives < 3 | candidat suivant | `LoadingNext` |
| `LoadingNext` | `LoadFailed` | tentatives >= 3 et `now_playing` Some | `prepared = None`, laisse finir le courant | `Playing` |
| `LoadingNext` | `LoadFailed` | tentatives >= 3 et pas de courant | `last_error` | `Error` |
| `Playing` | `PlaybackTick` : `t >= exit_at - fade` et `prepared` Some | mode avec sync requis | aligne le deck entrant (seek beat), active flags sync | `Syncing` |
| `Playing` | `PlaybackTick` : `t >= exit_at - fade` et `prepared` Some | `Fade`/`Cut` | — | `Crossfading` |
| `Playing` | `PlaybackTick` : `t >= exit_at - fade` sans `prepared` | temps restant > 2 s | charge/tente le suivant en urgence | `LoadingNext` |
| `Playing` | `TrackEnded` sans `prepared` | — | demande suivant en urgence ; sinon `EmergencyFade` | `LoadingNext` / `Error` |
| `Playing` | `DeckStalled { deck = actif }` | — | tente bascule sur `prepared` ou fondu d'urgence | `Crossfading` / `Error` |
| `Syncing` | `PhaseLocked { |err| <= 0.002 beat }` | deck entrant `deck_playing` | démarre le fondu | `Crossfading` |
| `Syncing` | `SyncTimedOut` (2 000 ms) | — | dégrade en `Fade` (sans tempo match) | `Crossfading` |
| `Syncing` | `DeckStalled { to }` | — | annule, reprend le sortant | `Playing` |
| `Crossfading` | `FadeCompleted` | — | finalise : arrête le sortant, reset pitch/EQ/volume, bascule `now_playing`, `RecordHistory` entrant, choisit le suivant | `LoadingNext` ou `Playing` (`prepared` déjà là) |
| `Crossfading` | `AbortTransition` | sortant encore en lecture | rampe retour 300 ms vers sortant | `Playing` |
| `Crossfading` | `AbortTransition` | sortant arrêté | `EmergencyFade` | `Idle` / `Error` |
| `Crossfading` | `EmergencyFade` | — | rampe 1,5 s vers silence + `Stop` | `Idle` |
| `Playing` / `LoadingNext` | `SetFinished` (durée cible atteinte, file épuisée) | — | fondu de sortie | `Crossfading` (piste `Outro`) puis `Idle` |
| toute phase active | `UserTakeover` | — | annule rampes, `StopAutoWrites`, restaure `SavedManualState`, laisse jouer | `Takeover` |
| toute phase active | `UserPause` | — | annule rampes, `Pause` decks, mémorise phase précédente | `Paused` |
| `Paused` | `UserResume` | phase mémorisée `Playing` et deck toujours prêt | `Play` | `Playing` |
| `Paused` | `UserResume` | sinon | relance chargement/préparation | `Preparing` |
| `Takeover` | `Resume` | un deck joue encore | réarme l'Auto-DJ sur le morceau courant, précharge le suivant | `Playing` |
| `Takeover` | `Resume` | aucun deck en lecture | `Preparing` |
| `Takeover` | `Start` | — | mémorise l'état manuel courant, `Preparing` | `Preparing` |
| toute phase | `Stop` | — | `Arreter` : fondu de sortie puis restauration + `Idle` | `Crossfading` → `Idle` |
| `Error` | `Retry` | — | remet `load_failures = 0`, relance | `Preparing` |
| `Error` | `Stop` | — | nettoie, restaure | `Idle` |
| `Idle`/`Playing` | `QueueUpdated(list)` | — | remplace la suite de la file sans casser le courant | inchangé |

#### Événements (entrée de `step`)

```rust
/// Événement pur injecté dans la machine à états.
pub enum AutoDjEvent {
    Start,
    Stop,
    UserTakeover,
    UserPause,
    UserResume,
    EmergencyFade,
    Retry,
    /// Nouvelle source/file ou file éditée.
    QueueUpdated(Vec<Track>),
    ConfigUpdated(AutoDjConfig),
    /// Réponse du worker de sélection.
    SelectionReady(NextSelection),
    /// Sélection impossible (pool vide, erreur SQLite).
    SelectionFailed(String),
    /// Résultat du chargement d'un deck par l'exécuteur.
    TrackReady { deck: usize, track_id: i64 },
    LoadFailed { deck: usize, track_id: i64, error: String },
    /// Analyse/beatgrid disponible pour un deck.
    AnalysisReady { deck: usize, bpm: Option<f32>, has_beatgrid: bool },
    /// Observation périodique (chaque tick UI).
    PlaybackTick(PlaybackObservation),
    /// Le PI de phase estime l'erreur courante (rempli par l'exécuteur via phase_error).
    PhaseSample { error_beats: f32 },
    PhaseLocked { error_beats: f32 },
    SyncTimedOut,
    FadeCompleted,
    AbortTransition,
    TrackEnded { deck: usize },
    DeckStalled { deck: usize },
}

/// Instantané pur de l'état moteur lu hors callback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackObservation {
    pub now_ms: u64,
    pub active_deck: usize,
    /// Position brute (trames) et position audible estimée (trames) par deck.
    pub position_frames: [u64; 2],
    pub audible_frames: [u64; 2],
    pub playing: [bool; 2],
    pub current_rate: [f32; 2],
    pub xruns: u64,
    pub deck_underruns: [u64; 2],
    pub buffer_frames: u32,
    pub sample_rate: u32,
}
```

`step(&mut self, event: AutoDjEvent, now_ms: u64) -> Vec<AutoDjCommand>` est **pur et déterministe** : aucune horloge murale interne (le temps vient de `PlaybackObservation.now_ms` ou du paramètre), aucun accès disque, aucun appel moteur. Les tests injectent des séquences d'événements et comparent les commandes produites.

### 3.4 Intégration avec l'existant (pièges connus)

- **`Attach` démarre la lecture** : `Deck::replace_consumer` (appelé par `EngineCommand::Attach`) met `state = Playing`. Après `load_deck(index, path)` pour un préchargement, l'exécuteur doit **immédiatement** appeler `engine.pause(index)` et vérifier `deck_playing(index) == false` avant de considérer le deck « préchargé ». Sans cela, le morceau suivant jouerait en avance (inaudible si le crossfader est de l'autre côté, mais audible en mode Thru et consommateur du buffer).
- **Seek handshake** : après `control.request_seek(frames)`, attendre `control.seek_ack() >= control.seek_generation()` avant `engine.play` (le handshake pré-roll de 0,15 s est déjà géré par le worker). Pour un morceau préchargé, le seek peut être demandé deck en pause ; le play attend l'acquittement.
- **`apply_tempo_sync` existant** : il lit `self.engine.sync_pair()` (dérivé des flags `decks[0..2].sync` et `sync_master`) et écrit `decks[follower].pitch` + `PlaybackControl`. L'Auto-DJ réutilise cette boucle sans la dupliquer : il met à jour `decks[i].sync`, `sync_master`, `decks[i].pitch` (champs miroirs UI) et envoie `engine.set_sync([...], master)` via l'exécuteur ; `apply_tempo_sync()` continue de calculer le pitch et le PI à 60 Hz. En `Takeover`/`Stop`, restaurer flags, pitch et `sync_master`, remettre `sync_correction` à 0 et réinitialiser `sync_controllers`.
- **Champs miroirs `DeckUi`** : les sliders UI de pitch, EQ, filtre et la case sync lisent/écrivent les champs de `DeckUi` puis poussent vers le moteur au changement. Toute écriture Auto-DJ (`set_eq_gain_db`, `set_pitch_semitones`, `set_filter_knob`) doit mettre à jour le champ miroir correspondant, sinon un geste utilisateur ultérieur réécrirait une valeur périmée.
- **Commande moteur saturée** : la file `EngineCommand` a une capacité de 64 ; `CommandError` est retenté au tick suivant (backoff 100 ms) et journalisé, sans jamais paniquer ni bloquer l'UI.
- **`BeatGrid` et hot cues** : `load_deck` charge déjà beatgrid et hot cues depuis SQLite ; l'analyse asynchrone (`analysis_rx`) peut compléter `deck.beatgrid` après coup → émettre `AnalysisReady` à chaque mise à jour et replanifier la transition si le morceau est encore en préchargement.
- **Historique** : appeler `library.record_history(track_id, deck as i64)` au moment où un morceau devient audible (au `TrackReady` pour un démarrage, au début du `Crossfading` pour l'entrant). Aucun appel SQLite dans le callback : l'appel est fait par l'exécuteur UI.

---

## 4. Algorithmes

### 4.1 Sélection du morceau suivant

#### Construction de la file

1. Résoudre la source en `Vec<Track>` : `crate_tracks(id)`, `playlist_tracks(id)` (smart évaluée ici), `Queue` → `get_track` pour chaque id dans l'ordre, `History` → `recent_history(limit)` remis en ordre chronologique et dédoublonné (ids consécutifs identiques supprimés).
2. Filtrer les pistes sans chemin exploitable (fichier absent) avec un `AutoDjNotice::TrackUnavailable`.
3. `AutoDjQueue { entries: Vec<QueueEntry>, cursor: usize }` ; `QueueEntry` est un instantané de `Track` (id, chemin, titre, artiste, album, durée, BPM, clé, énergie) pour ne pas garder de référence SQLite.

#### Mode séquentiel

Le suivant est `entries[cursor + 1]` (en sautant les ids de `unreadable`) ; à la fin de la file : arrêt si `allow_loop == false`, sinon retour à l'index 0 en sautant les `anti_repeat_count` derniers ids joués (et en évitant l'artiste du morceau courant si possible). Un morceau joué récemment dans une file séquentielle n'est **pas** sauté (l'utilisateur a ordonné la file) ; seule la répétition immédiate du même id est évitée.

#### Mode `Smart` (choix automatique dans le pool)

Candidats = pistes de la file non jouées dans les `anti_repeat_count` derniers titres et non jouées depuis `min_repeat_minutes` (défaut 45 min, d'après `Library::recent_history` fusionné avec l'historique de session), hors morceau courant, hors `unreadable`, hors même artiste que le morceau courant si une alternative existe.

Normalisation double/halftime : pour un candidat de BPM `b_c` et une référence `b_r`, choisir `f ∈ {0.5, 1, 2}` qui minimise `|f·b_c − b_r|` ; `bpm_eff = f·b_c` ; `delta_pct = 100·|bpm_eff − b_r| / b_r`. Cela permet d'enchaîner 70 et 140 BPM sans casser la mesure.

Score par candidat (borné `0..=1`, poids configurables `ScoreWeights`, défauts entre parenthèses) :

| Terme | Formule | Défaut |
| --- | --- | --- |
| BPM | `closeness = 1 − clamp(delta_pct / max_bpm_delta_pct, 0, 1)` ; `0` si `delta_pct > max_bpm_delta_pct` (défaut 6 %) | poids 0,40 |
| Clé | `1.0` si `camelot_compatible(clé_courante, clé_candidat)`, `0.5` si l'une des deux est inconnue, `0.0` si incompatibles (exclu si `strict_key`) | poids 0,25 |
| Énergie | `1 − clamp(|energy_c − energy_cible| / 100, 0, 1)` ; `0.5` si énergie inconnue ; `energy_cible = clamp(energy_courante + drift_par_morceau, 0, 100)` ou valeur fixe de config | poids 0,20 |
| Fraîcheur | `1.0` si jamais joué ; `1 − position / anti_repeat_count` si joué avant la fenêtre ; `0` dans la fenêtre (exclu) | poids 0,15 |
| Durée | pénalité `×0.5` si `durée < fade + 20 s` ; exclu si `durée < 8 s` sauf file d'un seul élément | — |

`score = 0.40·bpm + 0.25·clé + 0.20·énergie + 0.15·fraîcheur`, puis pénalité durée. Départage déterministe : hash `splitmix64(seed ^ (track_id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (current_id as u64))` (pas de `HashMap`, pas de `rand`, tri stable par `(score desc, hash, track_id asc)`). `seed` vient de la config (`None` → dérivé de `current_track_id` et de l'index de file, donc reproductible en test).

**Repli en cascade** (jamais de silence par manque de candidat) : si aucun candidat ne passe les filtres stricts, relâcher dans cet ordre — (1) clé incompatible acceptée avec score clé 0, (2) fenêtre BPM élargie à `2 × max_bpm_delta_pct`, (3) anti-répétition réduite de moitié, (4) n'importe quelle piste lisible non marquée `unreadable` (y compris le morceau courant si c'est le seul). Le niveau de repli est renvoyé dans `NextSelection.reason` et affiché dans l'UI.

```rust
/// Décision de sélection produite par le worker (pure, testable).
pub struct NextSelection {
    pub request_id: u64,
    pub track: Track,
    /// Score 0..1 ; 0 pour une sélection séquentielle.
    pub score: f32,
    pub bpm_delta_percent: f32,
    pub key_compatible: bool,
    pub fallback_level: u8,
    pub reason: SelectionReason,
}

pub enum SelectionReason {
    QueueOrder { index: usize },
    QueueLoop { skipped: usize },
    Scored { bpm_delta_percent: f32, key_compatible: bool, energy: Option<u8> },
    Fallback { level: u8, detail: String },
    OnlyRemaining,
}
```

### 4.2 Choix du type de transition

La transition est planifiée dès que le morceau suivant est choisi (avant chargement) puis confirmée/ajustée quand `AnalysisReady` fournit la beatgrid réelle du morceau préchargé.

```rust
/// Raison lisible du choix de transition (affichée dans l'UI et journalisée).
pub enum TransitionReason {
    AutoTempoMatch { semitones: f32 },
    AutoFade { detail: FadeReason },
    AutoCut { detail: CutReason },
    Fixed(TransitionMode),
    DegradedFromTempoMatch { cause: String },
    Emergency { detail: String },
}
```

Règles du mode `Auto` (dans l'ordre, première qui s'applique) :

| Condition | Mode | Durée | Sync |
| --- | --- | --- | --- |
| Morceau courant `< 8 s` ou restant `< fade + 2 s` | `Cut` | 0 | non |
| `Fade`/`TempoMatch` et durée min des deux `< 15 s` | `Fade` | `max(1.0, min(3.0, 0.25·durée_min))` | non |
| Mode `Fade`/`TempoMatch`, une durée `< 2·fade + 5 s` | `Fade` | `min(fade, 0.25·durée_min − 1.0)`, plancher 1 s | non |
| BPM des deux connus, beatgrids des deux présentes, `|semitones| ≤ max_semitones` (6 par défaut) | `TempoMatch` | `fade` quantifiée sur mesures (ci-dessous) | oui |
| BPM/beatgrid manquants ou `|semitones| > 6` | `Fade` | `fade` (ou allongée si calme) | non |
| Énergie des deux `< 35` (calme) | `Fade` | `min(fade × 1.5, 12 s)` | non |
| Énergie du courant `> 75` et suivant `> 75` | `TempoMatch` si possible, sinon `Fade` | `max(4 s, fade × 0.75)` quantifiée | si possible |
| Politique fixée par l'utilisateur (`Fondu`, `Coupe`, `Tempo match`) | mode fixé | `fade` / 0 / `fade` | `TempoMatch` seulement ; si BPM manquant → `Fade` dégradé |

- **Quantification sur mesures** (`quantize_fade_to_bars = true`) : `beats_per_bar = 4`, `bars = round(fade · bpm_ref / (4·60))` borné à `1..=16`, `durée = bars · 4 · 60 / bpm_ref` (ex. 128 BPM, cible 6 s → 3 mesures = 5,625 s).
- **Échange de basses** (`bass_swap = true`, activé pour `Fade`/`TempoMatch` de durée ≥ 2 s) : sur `p ∈ [0, 1]`, l'EQ Low du sortant reste à 0 dB pour `p < 0.5`, puis descend linéairement en dB de 0 à −60 dB sur `p ∈ [0.5, 1]` ; l'EQ Low de l'entrant est à −60 dB pour `p < 0.5`, puis remonte de −60 à 0 dB sur `p ∈ [0.5, 1]`. Les deux rampes sont complémentaires et se terminent exactement à 0 dB, valeur restaurée en fin de transition. Si le morceau suivant n'a pas de basses (analyse non disponible), l'échange est désactivé.
- **Effets et filtre** : hors périmètre MVP (aucun effet master, aucun filtre automatique). Extension ultérieure possible : balayage de filtre sur le sortant dans les 25 % finaux (`set_filter_knob`) et écho de sortie via un slot de deck libre, à spécifier séparément.

### 4.3 Points d'entrée/sortie et beatgrid

- **Entrée du morceau suivant** (`entry_seconds`), par priorité :
  1. hot cue nommé (comparaison insensible à la casse) contenant `intro`, `in`, `mix`, `start` ou `drop` (le plus petit temps ≥ 0) via `Library::load_hot_cues` ;
  2. premier temps de la beatgrid `BeatGrid::first_beat_seconds()` s'il est dans `[0, min(15 s, 0.1·durée)]` ;
  3. `0.0`.
  Puis borner à `[0, durée − fade − 2 s]` (min 0).
- **Sortie du morceau courant** (`exit_seconds`), par priorité :
  1. hot cue nommé contenant `outro`, `out`, `mix out` ou `fin` ;
  2. si `max_track_seconds` (optionnel) est défini et que la position le dépasse : borne sur le temps le plus proche ;
  3. sinon `durée − fade − tail_guard` (`tail_guard = 0.5 s`).
  Le temps obtenu est **calé sur le temps inférieur** de la beatgrid : `phase = BeatGrid::phase_at(t)`, `t_calé = t − phase · (60 / bpm_local)`. Pour une beatgrid mono-ancre, `bpm_local = BeatGrid::bpm()`. Pour une grille multi-ancres, prendre le BPM de la dernière ancre dont `seconds <= t` (itération sur `BeatGrid::anchors()` ; aucun changement de `BeatGrid` requis). Si `t_calé < position_courante + 2 s`, démarrer immédiatement en `Cut` (ou fondu court 1 s).
- **Phase initiale** : l'entrant est positionné sur `entry_seconds` (calé sur temps si beatgrid) ; l'alignement fin de phase est fait par seek avant le fondu (§4.4), pas par un décalage de l'entrée.
- **Boucle** : ne jamais activer de boucle Auto-DJ (le worker stretch wrap par seek peut produire un léger raccord, cf. `ARCHITECTURE.md`).

### 4.4 Synchronisation BPM/phase et rampes de tempo

Réutilisation directe de l'existant (`apply_tempo_sync`, `SyncController`, `phase_error`, `BeatGrid::phase_at`, `PlaybackControl`) :

1. **Cadencement** : au début de `Syncing`, l'exécuteur (ou la machine via commandes) pose `decks[from].sync = false`, `decks[to].sync = true`, `sync_master = from + 1`, et envoie `engine.set_sync([flags], master)`. Le couple renvoyé par `sync_pair()` est `(from, to)`.
2. **Pitch de base** : `apply_tempo_sync` calcule déjà `semitones = 12 · log2(bpm_master · rate_master / bpm_follower)` borné à ±12 demi-tons ; on ajoute une garde en amont : si `|semitones| > max_semitones` (6 par défaut), on ne passe pas en `TempoMatch` (transition `Fade`), pour éviter un pitch extrême et une qualité dégradée.
3. **Rampe de tempo** : pour éviter un saut brutal de hauteur, l'Auto-DJ n'écrit pas `pitch` d'un coup ; il interpole `semitones` de la valeur actuelle (0 pour l'entrant) vers la cible sur `tempo_ramp_ms` (défaut 400 ms) à chaque tick, en mettant à jour `decks[to].pitch` et `control.set_pitch_semitones(valeur_courante)`. Le worker applique immédiatement la vitesse ; `apply_tempo_sync` réécrit la cible dès que le flag sync est actif — pour éviter le conflit, la rampe est appliquée **avant** l'activation des flags : la rampe se termine pendant que le deck entrant est encore inaudible (volume/crossfader côté sortant), puis `set_sync` est posé. En pratique : `Syncing` dure au moins `tempo_ramp_ms`.
4. **Alignement de phase par seek (grossier)** : dès que le deck entrant est chargé en pause et que ses BPM/beatgrids sont connus, calculer la phase cible : au moment où l'entrant devra commencer (temps courant audible du sortant + délai jusqu'au début du fondu), la phase du sortant est `phase_sortant = BeatGrid::phase_at(pos_sortant_audible + delta)`. L'entrant doit avoir la même phase à son point d'entrée : décalage en temps `Δt = phase_error(phase_sortant, phase_entrant) · 60 / bpm_entrant` (signe tel que `phase_entrant` augmente pour rejoindre `phase_sortant`), converti en trames `Δframes = round(Δt · sample_rate)` et appliqué par `control.request_seek(entry_frames + Δframes)`. Comme le seek règle la phase à ±1 trame (modulo sa latence de pré-roll et le handshake existant), le PI n'a plus qu'une erreur résiduelle faible.
5. **Verrouillage fin (PI existant)** : `apply_tempo_sync` lit `audible_position_frames` des deux decks et met à jour `SyncController` (`kp = 0.4`, `ki = 0.05`, `max_correction = 0.02`) à 60 Hz. `Syncing` observe `error_beats = phase_error(phase_sortant, phase_entrant)` via `PhaseSample` :
   - si `|error_beats| <= sync_lock_threshold_beats` (défaut `0.002` temps ≈ 0,94 ms à 128 BPM, cohérent avec le critère < 1 ms de `SPEC-V2.md`) et que `deck_playing(to)` est vrai → `PhaseLocked` → démarrer le fondu ;
   - si le temps écoulé depuis l'entrée en `Syncing` dépasse `sync_timeout_ms` (défaut 2 000 ms) → `SyncTimedOut` → `Crossfading` en `Fade`, sans coupure.
6. **Pendant le fondu** : le sortant reste maître (son pitch ne change pas), le PI continue de corriger le suiveur. En fin de fondu (`FadeCompleted`), le deck entrant devient maître ; on coupe les flags de sync (`[false, false]`), on remet `sync_correction = 0`, et on laisse le pitch du nouveau morceau à sa valeur de tempo match (ou on revient progressivement à 0 si `restore_pitch_after_transition = true` ; défaut : conserver le tempo match pour éviter une dérive audible, choix ouvert §9).
7. **Rampes de tempo pendant le fondu** : aucune rampe supplémentaire (pas de tempo drift) dans le MVP.

### 4.5 Pilotage crossfader, volumes, EQ, filtres, effets

- **Fondu principal (A ↔ B)** : le crossfader va de `0.0` (A) à `1.0` (B). Progress `p = clamp((now_ms − started_ms) / durée_ms, 0, 1)`. Le mapping `gains(curve, crossfader)` du moteur fait le reste. Avec la courbe `Smooth` (forcée si `force_smooth_curve`, restaurée en fin), `x = p` si A→B, `x = 1 − p` si B→A. Courbe de progression : `smoothstep(p) = p·p·(3 − 2p)` pour éviter les ruptures de pente en début/fin.
- **Écrire à chaque tick** : `engine.set_crossfader(x)` (atomique lu par bloc de 256 trames ≈ 5,3 ms à 48 kHz, soit un pas de gain toutes ~3 blocs maximum). Acceptable pour le MVP ; le lissage par échantillon exigerait une rampe dans le moteur (hors périmètre, voir §8).
- **Volumes de deck** : le fondu principal ne touche pas aux volumes A/B (laissés à 1.0). Les volumes de deck servent au fondu de sortie (fin de set / dernier morceau / urgence) : `v = v_départ · (1 − smoothstep(p))`, puis `engine.set_deck_volume(deck, v)` ; jamais au-dessus de 1.0.
- **Bascule `Cut`** : au tick de transition (temps `t >= exit`), exécuter dans l'ordre : `Play(to)` (le deck entrant est déjà calé et sa requête de lecture part le même tick), `set_crossfader(côté entrant)`, puis au tick suivant `Stop(from)` (ou `Pause`). Le deck entrant étant déjà en lecture ou le devenant dans le même bloc de commandes, il n'y a pas de bloc silencieux entre les deux.
- **EQ (échange de basses)** : `engine.set_eq_gain_db(deck, EqBand::Low, db)` + mise à jour du miroir `decks[deck].eq_db[0]`. En fin de transition, réécrire 0 dB sur les deux decks (et miroir).
- **Filtres / effets** : non pilotés au MVP ; l'exécuteur laisse `set_filter_knob`, `set_deck_effect` et `set_master_effect` à l'utilisateur. Toute valeur non nulle posée manuellement n'est pas modifiée.
- **Finalisation** : à `p = 1` : `set_crossfader(1.0 ou 0.0 exact)` ; `engine.stop(from)` (retire le consommateur, libéré par `drain_retired`) ; remettre `decks[from].pitch = 0`, `control.set_pitch_semitones(0)`, `control.set_sync_correction(0)`, EQ Low 0 dB, `decks[from].sync = false`, volume deck à 1.0 ; basculer `now_playing` sur l'entrant ; le deck sortant est réutilisé au prochain préchargement (qui repasse par `load_deck` et `pause`).

### 4.6 Morceaux courts, calmes, longs, dernière piste

| Cas | Détection | Traitement |
| --- | --- | --- |
| Très court (`< 8 s`, jingle/voix) | `duration_seconds` | `Cut` immédiat ou fondu 1 s ; le suivant est déjà préchargé ; si c'est le seul morceau → fondu de sortie court |
| Court (`8–30 s`) | durée | fondu réduit `max(1.0, min(3.0, 0.25·durée))`, pas d'échange de basses si durée < 4 s |
| Calme (`énergie < 35` ou `bpm < 80`) | énergie/BPM | fondu allongé `min(1.5·fade, 12 s)` ; pas de tempo match sous 70 BPM (préférer double/halftime dans la sélection) |
| Long (`> 8 min`) | durée | option `max_track_seconds` (défaut 360 s si activé) : sortie calée sur un temps vers `max_track_seconds − fade` ; sinon lecture complète |
| Dernière piste / fin de set | file épuisée ou durée cible | fondu de sortie sur volume de deck (pas de crossfader vers un deck vide), puis `Stop` et `Idle` |

### 4.7 Absence de beatgrid ou d'analyse

- **Beatgrid persistée** (`Library::load_beatgrid`) toujours prioritaire ; sinon beatgrid générée par l'analyse (`BeatGrid::from_analysis(first_beat_seconds, bpm)` déjà fait dans `update_analysis`) ; sinon BPM seul (`AnalysisResult::bpm`) → grille éphémère `BeatGrid::new(0.0, bpm)` pour la phase uniquement (pas de calage sur premier temps fiable).
- **Analyse absente au chargement** : `load_deck` lance déjà `spawn_analysis` ; l'Auto-DJ attend `AnalysisReady` jusqu'à `analysis_wait_ms` (défaut 1 500 ms après `TrackReady`) avant de figer le plan de transition ; si toujours rien → `Fade` sans sync, durée bornée par la durée connue (`Track::duration_seconds`) ou 4 s par défaut. `AnalysisReady` tardif met à jour le plan tant que le fondu n'a pas commencé.
- **BPM inconnu** : jamais de `TempoMatch` ; sélection sur durée/énergie/clé ; fondu simple. Si la durée est aussi inconnue : fondu de 4 s et `tail_guard` de 2 s, ou sortie sur changement de piste si `TrackEnded` survient.
- **Sans énergie ni clé** : score neutre (0.5) sur ces termes, pas d'exclusion.
- **Morceau sans énergie mais avec beatgrid** : `TempoMatch` reste possible.

### 4.8 Erreurs, morceaux illisibles et abandons

- **Échec de chargement** (`load_deck` retourne une erreur, ou `spawn_decoder_controlled` échoue) : `LoadFailed` → ajouter l'id à `unreadable` (pour la session), incrémenter `load_failures`, demander le candidat suivant. Maximum `max_load_attempts = 3` consécutifs : au-delà, si un morceau joue encore, laisser finir sans préchargement puis fondu de sortie et `Error` ; sinon `Error { AucunePisteLisible }`. `Retry` remet les compteurs à zéro et retente la file.
- **Piste supprimée/déplacée entre la construction de la file et le chargement** : traitée comme `LoadFailed`.
- **Analyse en échec** : non bloquant, le morceau reste jouable sans sync ; erreur affichée dans le journal.
- **Trame de sortie absente / device perdu** : `SeamlessApp` bascule déjà en mode sans sortie (`output.is_none()`); l'Auto-DJ reçoit `Stop`/`Error` immédiatement et n'émet plus de commandes de lecture.
- **Underrun / deck entrant arrêté en cours de fondu** (`!deck_playing(to)` ou `deck_underruns[to]` augmente) : `AbortTransition` → rampe inverse 300 ms vers le sortant ; si le sortant n'est plus en lecture → `EmergencyFade`.
- **Fin de morceau imprévue** (`TrackEnded`, position proche de la durée alors que la transition n'a pas commencé) : si `prepared` existe → `Crossfading` en `Cut` immédiat ; sinon → `LoadingNext` urgent (chargement sur le deck libre, fondu croisé 500 ms dès que prêt) ; si échec → `EmergencyFade`.
- **File de commandes saturée** : retenter au tick suivant ; au-delà de 1 s d'échec répété, passer en `Error` récupérable.
- **Horloge UI suspendue** (fenêtre minimisée, machine en veille) : les ticks s'arrêtent ; le moteur continue de jouer le buffer déjà décodé jusqu'à la fin du morceau. Au réveil, si `position > exit + 5 s` ou `TrackEnded`, l'Auto-DJ applique le chemin d'urgence (`EmergencyFade` ou bascule immédiate si `prepared`). Prévoir `ctx.request_repaint_after(Duration::from_millis(16))` seulement quand l'Auto-DJ est actif pour limiter ce cas (l'UI demande déjà un repaint permanent).

---

## 5. API et structures de données

### 5.1 Configuration

```rust
/// Source de la file Auto-DJ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueSource {
    Crate(i64),
    Playlist(i64),
    /// File d'attente manuelle (identifiants de pistes).
    Queue(Vec<i64>),
    History { limit: usize },
}

/// Mode de parcours de la file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMode {
    /// Respecte l'ordre de la file (saut des illisibles uniquement).
    Sequential,
    /// Scoring BPM/clé/énergie/fraîcheur dans le pool de la file.
    Smart,
}

/// Politique de transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionPolicy {
    Auto,
    Fixed(TransitionMode), // réutilise library::automix::TransitionMode
}

/// Poids du scoring Smart (somme normalisée à 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoreWeights {
    pub bpm: f32,
    pub key: f32,
    pub energy: f32,
    pub freshness: f32,
}

/// Configuration complète, persistée en JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoDjConfig {
    pub source: QueueSource,
    pub selection: SelectionMode,
    pub transition_policy: TransitionPolicy,
    pub fade_seconds: f64,              // défaut 6.0, borné 1.0..=12.0
    pub quantize_fade_to_bars: bool,    // défaut true
    pub bass_swap: bool,                // défaut true
    pub force_smooth_curve: bool,       // défaut true
    pub max_bpm_delta_percent: f32,     // défaut 6.0
    pub max_semitones: f32,             // défaut 6.0
    pub strict_key: bool,               // défaut false
    pub weights: ScoreWeights,          // défaut 0.40 / 0.25 / 0.20 / 0.15
    pub energy_drift_per_track: i8,     // défaut 0
    pub min_track_seconds: f64,         // défaut 8.0
    pub max_track_seconds: Option<f64>, // défaut Some(360.0) (choix ouvert §9)
    pub anti_repeat_count: usize,       // défaut 10
    pub min_repeat_minutes: u32,        // défaut 45
    pub allow_loop: bool,               // défaut false
    pub set_duration_minutes: Option<u32>, // défaut None
    pub tail_guard_seconds: f64,        // défaut 0.5
    pub tempo_ramp_ms: u32,             // défaut 400
    pub sync_lock_threshold_beats: f32, // défaut 0.002
    pub sync_timeout_ms: u32,           // défaut 2000
    pub analysis_wait_ms: u32,          // défaut 1500
    pub max_load_attempts: u8,          // défaut 3
    pub emergency_fade_ms: u32,         // défaut 1500, borné 500..=5000
    pub implicit_takeover_on_manual: bool, // défaut true
    pub random_seed: Option<u64>,       // None = dérivé déterministe
}
```

`AutoDjConfig::default()` fournit les valeurs ci-dessus ; `sanitize(&mut self)` borne les plages (mêmes bornes que le moteur : pitch, volumes, durées) et est appelé après désérialisation.

### 5.2 File, plan et transition active

```rust
/// Entrée figée de la file (instantané de `Track`).
#[derive(Debug, Clone, PartialEq)]
pub struct QueueEntry {
    pub track_id: i64,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub duration_seconds: Option<f64>,
    pub bpm: Option<f32>,
    pub musical_key: Option<String>,
    pub energy: Option<u8>,
}

/// File et curseur.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoDjQueue {
    pub source: QueueSource,
    pub entries: Vec<QueueEntry>,
    pub cursor: usize, // index du morceau courant (0 avant démarrage)
}

/// Plan détaillé d'une transition, dérivé de `AutomixTransition` + points de mix.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedTransition {
    pub from_track_id: i64,
    pub to_track_id: i64,
    pub mode: TransitionMode,
    pub duration_seconds: f64,
    /// Rapport de vitesse entrant / sortant (1.0 hors tempo match).
    pub tempo_ratio: f32,
    pub semitones: f32,
    pub exit_seconds: f64,
    pub entry_seconds: f64,
    pub use_bass_swap: bool,
    pub requires_sync: bool,
    pub reason: TransitionReason,
}

/// Transition en cours d'exécution.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveTransition {
    pub plan: PlannedTransition,
    pub from_deck: usize,
    pub to_deck: usize,
    pub started_ms: u64,
    pub phase: ActiveTransitionPhase, // Syncing | Fading | Outro | Emergency
    pub saved_crossfader: f32,
    pub saved_curve: CrossfaderCurve,
    pub saved_eq_low: [f32; 2],
}
```

`plan_automix` reste utilisé pour valider une file complète en amont (tests existants, bouton « Automix 5 ») ; `PlannedTransition` est construit par `plan_transition(...)` qui réutilise `TransitionMode` et `camelot_compatible`.

### 5.3 Événements, commandes, statut

```rust
/// Commandes envoyées par la machine à états à l'exécuteur UI.
#[derive(Debug, Clone, PartialEq)]
pub enum AutoDjCommand {
    Load { deck: usize, track_id: i64, path: String, entry_seconds: f64, start_paused: bool },
    Play { deck: usize },
    Pause { deck: usize },
    Stop { deck: usize },
    Seek { deck: usize, frames: u64 },
    SetCrossfader(f32),
    SetDeckVolume { deck: usize, volume: f32 },
    SetEqLowDb { deck: usize, db: f32 },
    SetPitchSemitones { deck: usize, semitones: f32 },
    SetSyncMode { sync: [bool; 2], master: u8 },
    RestoreManual(SavedManualState),
    RecordHistory { track_id: i64, deck: usize },
    RequestSelection(SelectionRequest),
    EmergencyFade { duration_ms: u32 },
    Notify(AutoDjNotice),
}

/// État manuel mémorisé au démarrage et restauré en Takeover/Stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SavedManualState {
    pub crossfader: f32,
    pub curve: CrossfaderCurve,
    pub deck_volumes: [f32; 2],
    pub eq_low_db: [f32; 2],
    pub pitch_semitones: [f32; 2],
    pub sync: [bool; 2],
    pub sync_master: u8,
}

/// Snapshot immuable pour l'affichage UI.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoDjStatus {
    pub phase: AutoDjPhase,
    pub active_deck: Option<usize>,
    pub current: Option<TrackSummary>,
    pub next: Option<NextTrackPreview>, // titre, artiste, BPM, score, raison, transition prévue
    pub transition: Option<TransitionProgress>, // progression 0..1, mode, temps restant ms
    pub sync_error_ms: Option<f32>,
    pub ms_until_transition: Option<u64>,
    pub last_error: Option<String>,
    pub journal: VecDeque<AutoDjNotice>, // capacité 8, UI uniquement
    pub stats: AutoDjStats,
}

/// Statistiques de session (hors callback).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AutoDjStats {
    pub tracks_started: u64,
    pub transitions_completed: u64,
    pub transitions_fallbacks: u64,
    pub tracks_skipped: u64,
    pub load_failures: u64,
    pub takeovers: u64,
    pub emergency_fades: u64,
}
```

`AutoDjNotice` : enum de messages typés (`Started`, `TrackLoaded`, `TrackSkipped { track_id, reason }`, `TransitionStarted { mode, duration_ms }`, `TransitionCompleted`, `Fallback { level }`, `Takeover`, `Paused`, `EmergencyFade`, `Error`), affichés localement et éventuellement poussés dans le statut UI. `TrackSummary`/`NextTrackPreview` sont des vues dérivées de `QueueEntry` + score (aucun accès SQLite dans l'UI).

### 5.4 Persistance

- Aucune migration SQLite : la table `settings (key TEXT PRIMARY KEY, value TEXT)` existe depuis la v1 (`SCHEMA_VERSION = 2` inchangé).
- Nouvelles méthodes dans `src/library/mod.rs` :

```rust
impl Library {
    /// Lit un réglage texte par clé.
    pub fn get_setting(&self, key: &str) -> Result<Option<String>, LibraryError> { /* SELECT value ... */ }
    /// Écrit ou remplace un réglage texte (upsert).
    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<(), LibraryError> { /* INSERT ... ON CONFLICT(key) DO UPDATE */ }
}
```

- Clés utilisées :
  - `auto_dj.config.v1` : JSON manuel de `AutoDjConfig` (via `serde_json::json!`, lecture tolérante champ par champ avec valeurs par défaut, puis `sanitize()` ; pas de `serde` dérivé).
  - `auto_dj.queue.v1` : `{ "source": {...}, "track_ids": [...], "cursor": n }` ; au chargement, les ids absents de `tracks` sont retirés.
- Au démarrage : config et file restaurées, phase `Idle` **jamais** de reprise automatique de lecture. Base indisponible : fonctionnement en mémoire, avertissement dans le panneau.
- Écriture atomique si fichier annexe (non retenu : tout passe par SQLite déjà transactionnel).

### 5.5 Interactions avec les modules existants

| Module | Interaction |
| --- | --- |
| `EngineHandle` | Utilisé tel quel : `set_crossfader`, `set_deck_volume`, `set_eq_gain_db`, `set_sync`, `set_track_info`, `play`, `pause`, `stop`, `deck_playing`, `crossfader`, `meters`, `shared()` via `AudioSnapshot::capture`. Aucune nouvelle commande moteur. |
| `DeckAction` (`src/ui/app.rs`) | Ajout des variantes `AutoDj(AutoDjUiAction)` ou variantes dédiées (`AutoDjStart`, `AutoDjStop`, `AutoDjTakeover`, `AutoDjPauseResume`, `AutoDjEmergency`, `AutoDjRetry`) traitées dans `apply_actions` ; `load_deck` reste l'unique point de chargement (appelé par l'exécuteur). Les actions utilisateur de l'exécuteur (`SetCrossfader`, etc.) peuvent être appliquées directement dans `apply_auto_dj_commands` ou poussées dans `actions` pour respecter le point de mutation unique ; privilégier `actions` pour les actions UI et l'appel direct pour les ticks. |
| `Library` (`src/library/mod.rs`) | `crate_tracks`, `playlist_tracks`, `get_track`, `recent_history`, `record_history`, `load_beatgrid`, `load_hot_cues`, `suggest_tracks` (réutilisé tel quel pour le bouton existant), + `get_setting`/`set_setting`. Accès SQLite uniquement worker/UI, jamais callback. |
| `DiagnosticsMonitor` | L'exécuteur lit `AudioSnapshot::capture(&engine)` à chaque tick (déjà prévu pour être appelable hors callback) et surveille `xruns`, `deck_underruns`, `deck_playing`, `buffer_frames`. Les stats Auto-DJ sont ajoutées au panneau Diagnostics (section « Auto-DJ » : transitions, sauts, prise de main, dernier fallback). Aucun nouveau `CounterKind` requis. |
| `PlaybackControl` | `request_seek`, `seek_generation/seek_ack`, `set_pitch_semitones`, `set_sync_correction`, `audible_position_frames`, `current_rate`, `position_frames`, `set_braking`/`brake_ms` (via `DeckAction::Stop`). |
| `audio/record.rs` | Aucune modification. Si un `RecordingSession` est actif, l'Auto-DJ est transparent (la prise master post-limiteur enregistre tout). Option lot I : pousser un `CueMarker` (titre, artiste, position en trames depuis le début de l'enregistrement) à chaque morceau pour générer la feuille `.cue` complète (`write_cue_for_recording`). |
| `video.rs` / `karaoke.rs` | Les transitions vidéo suivent déjà le crossfader (`SyncedTransition`) : rien à changer. Option : exclure de la file les morceaux accompagnés d'un `.cdg` (karaoké) en mode Auto-DJ, ou les jouer sans transition (`Fade` long) ; par défaut `skip_karaoke = true` dans la sélection. |
| `controller/mapping.rs` | Ajout de `MappingAction::{AutoDjToggle, AutoDjTakeover, AutoDjPauseResume, AutoDjEmergency}` (`to_json`/`from_json` : `auto_dj_toggle`, `auto_dj_takeover`, `auto_dj_pause_resume`, `auto_dj_emergency`), validation triviale, tests aller-retour. `apply_mapping_action` les traduit en `DeckAction::AutoDj*`. |
| `controller/lua.rs` | Hors MVP ; extension ultérieure optionnelle `autodj.toggle()`, `autodj.takeover()` via `ScriptAction` (aucune modification de sandbox requise pour le cœur). |

---

## 6. Plan d'implémentation par étapes

Chaque lot est compilable, testé (`cargo test --all-targets`), formaté et clippy-propre avant le lot suivant. Commits conventionnels (`feat(library): ...`, `feat(ui): ...`, `test(...)`, `docs: ...`). Aucune dépendance ajoutée : pas d'ADR nécessaire sauf ajout ultérieur d'une crate (à éviter).

| Lot | Contenu | Fichiers | Dépend de | Tests du lot |
| --- | --- | --- | --- | --- |
| **L0 — Socle** | Types config/file/statut, `sanitize`, sérialisation JSON manuelle (`serde_json::Value`), `Library::get_setting`/`set_setting`, chargement d'une `QueueSource` en `Vec<Track>` | `src/library/auto_dj.rs`, `src/library/mod.rs` | — | unitaires : bornes config, aller-retour JSON, settings upsert, résolution crate/playlist/queue/history |
| **L1 — Sélection** | Scoring Smart, double/halftime, anti-répétition, fraîcheur, repli en cascade, hash déterministe, mode séquentiel/boucle | `src/library/auto_dj.rs` | L0 | unitaires : formules, exclusion clé/BPM, replay 10 titres, fallback, déterminisme (même entrée → même sortie), file vide |
| **L2 — Planification** | `plan_transition` (mode Auto, règles §4.2), points d'entrée/sortie, calage beatgrid, quantification mesures, raisons | `src/library/auto_dj.rs` | L1 | unitaires : table de décision, snap sur temps, morceaux courts/calmes/longs, sans beatgrid, sans BPM |
| **L3 — Machine à états** | `AutoDjMachine`, événements, `step`, rampes (progress, smoothstep, EQ basse), fondu d'urgence, takeover/pause, erreurs ; aucune I/O | `src/library/auto_dj.rs` | L2 | unitaires : toutes les lignes du tableau §3.3, monotonie/endpoints des rampes, 0 commande après takeover, timers |
| **L4 — Worker & historique** | Thread `seamless-autodj` (mpsc), `poll_auto_dj`, `record_history` au démarrage/transition, chargement de file via bibliothèque | `src/library/auto_dj.rs`, `src/ui/auto_dj.rs` | L3 | test worker (mock demande/réponse), test bibliothèque : historique enregistré |
| **L5 — Exécution A/B** | `AutoDjRuntime`, intégration `SeamlessApp` (champs, `step` avant `apply_tempo_sync`, `DeckAction::AutoDj*`), chargement préchargé en pause + seek handshake, fondu crossfader, coupe, finalisation, boucle | `src/ui/auto_dj.rs`, `src/ui/app.rs` | L4 | intégration `tests/auto_dj.rs` : enchaînement de 5 WAV synthétiques, pas de silence, limiteur, `no_alloc` étendu |
| **L6 — Sync auto** | Alignement par seek, activation flags + `sync_master`, rampe pitch, seuil de verrouillage/timeout, restauration en fin de fondu et en takeover | `src/ui/auto_dj.rs`, `src/ui/app.rs` | L5 | intégration : dérive < 1 ms sur 60 s simulées (modèle `tests/sync_latency.rs`), dégradation sans BPM, restauration flags |
| **L7 — Sécurité & erreurs** | Takeover implicite (mouvement manuel), pause/reprise, fondu d'urgence, abandon transition (underran), fin imprévue, fichiers illisibles, `Retry` | `src/library/auto_dj.rs`, `src/ui/auto_dj.rs`, `src/ui/app.rs` | L6 | unitaires + intégration : fichier supprimé, underrun simulé, latence takeover ≤ 1 tick |
| **L8 — UI & contrôleurs** | Panneau Auto-DJ, pastille barre supérieure, clavier (`Échap`, `Maj+Échap`, `F9`), mapping MIDI, stats dans Diagnostics, `docs/manual-tests.md` | `src/ui/app.rs`, `src/controller/mapping.rs`, `docs/manual-tests.md` | L7 | compilation UI, tests mapping JSON, revue manuelle des libellés |
| **L9 — Persistance & finitions** | Restauration config/file au démarrage, `docs/ARCHITECTURE.md`, `docs/roadmap.md`, option marqueurs `.cue`, scénarios manuels complets, passe finale `fmt`/`clippy`/`test`/`release` | docs, `src/ui/auto_dj.rs`, `src/ui/app.rs` | L8 | tests persistance, CI verte, rapport `docs/reviews/` |

**Dépendances** : L0 → L1 → L2 → L3 → L4 → L5 → L6 → L7 → L8 → L9. L1 et L0 sont parallélisables avec la rédaction des scénarios manuels ; L4 et L2 peuvent avancer en parallèle après L1. Ne pas commencer L5 avant que L3 soit entièrement couvert par ses tests de table.

**Fichiers à ne pas toucher** : `src/audio/engine.rs`, `src/audio/backend.rs`, `src/audio/decode.rs`, `src/audio/stretch.rs`, `src/deck/control.rs`, `src/deck/sync.rs`, `src/dsp/*` (sauf besoin démontré par un test, traité dans un lot séparé avec revue).

---

## 7. Tests et critères d'acceptation

### 7.1 Tests unitaires (dans `src/library/auto_dj.rs`)

- Config : bornes (`fade_seconds`, `emergency_fade_ms`, poids normalisés), `sanitize` idempotent, JSON manquant/corrompu → défauts.
- File : résolution des 4 sources, dédoublonnage historique, ids inconnus ignorés, file vide.
- Sélection : score BPM/clé/énergie/fraîcheur, double/halftime (70↔140), clé incompatible rejetée si `strict_key`, anti-répétition (`anti_repeat_count` et `min_repeat_minutes`), même artiste évité, repli niveau 1→4, sortie strictement déterministe (même `seed`, même résultat ; pas d'itération `HashMap`).
- Planification : chaque ligne du tableau §4.2, modes fixés, dégradation `TempoMatch → Fade`, quantification mesures, calage sur temps, entrée hot cue/beatgrid/0, sortie hot cue/durée, morceau `< 8 s`, énergie calme, dernière piste.
- Machine à états : chaque transition du tableau §3.3, gardes, `step` sans lecture disque/alloc inutile, timers (`SyncTimedOut`, `analysis_wait_ms`), rampes (progression monotone, `smoothstep(0)=0`, `smoothstep(1)=1`, EQ basse exactement 0 dB aux extrémités), `EmergencyFade` 1,5 s ± 1 tick, 0 commande après `UserTakeover`.
- Persistance : `get_setting`/`set_setting` (upsert, lecture absente), sauvegarde/relecture config + file.

### 7.2 Tests d'intégration moteur (`tests/auto_dj.rs`)

- **Chaîne de 5 morceaux** : générer 5 WAV synthétiques (tonalités/rythmes différents, via `hound` en dev-dependency) dans un répertoire temporaire standard (`std::env::temp_dir()`), piloter `AutoDjRuntime` avec une horloge simulée à 60 Hz et un `Engine::render` par bloc de 256 trames ; vérifier :
  - aucune fenêtre RMS de 20 ms sous −60 dBFS entre le premier son et le début du fondu de sortie final (pas de cul entre morceaux, y compris en mode `Cut` : le premier bloc après bascule contient déjà le nouveau morceau) ;
  - aucune discontinuité d'échantillon > seuil de clic (heuristique : saut adjacents > 0,5 entre deux trames hors transitions de phase) ;
  - crête master ≤ `limiter.ceiling() + 1e-6` sur tous les blocs (limiteur toujours dernier) ;
  - `handle.deck_underruns` reste nul sur les decks utilisés (les morceaux sont préchargés/seekés avant lecture) ;
  - 5 morceaux → 5 entrées `RecordHistory` (via bibliothèque en mémoire).
- **Sans allocation** : étendre `tests/no_alloc.rs` (ou test dédié avec le même `CountingAllocator`) en appliquant les commandes Auto-DJ (crossfader, volumes, EQ, sync) entre les rendus : `Engine::render` doit toujours compter 0 allocation et 0 désallocation sur 1 000 blocs. Vérifier aussi que la machine à états (`step`) ne panique pas et n'est jamais appelée dans le callback (test structurel : aucun import de `audio` dans `library::auto_dj`).
- **Sync** : reprendre le modèle de `tests/sync_latency.rs` (deux platines simulées avec latences Signalsmith et cadence 60 Hz) et le piloter par les événements Auto-DJ : après `PhaseLocked`, `|error_beats| ≤ 0,002` et dérive < 1 ms sur 60 s simulées ; timeout déclenche bien `Fade` si le suiveur ne cale pas.
- **Takeover** : après `UserTakeover`, aucune commande `SetCrossfader`/`SetDeckVolume`/`SetEqLowDb`/`SetSyncMode` sur les 60 ticks suivants ; les valeurs restaurées correspondent à `SavedManualState` ; les decks continuent de jouer.
- **Erreurs** : chemin inexistant → `LoadFailed` puis saut, 3 échecs → `Error` ; underrun simulé de l'entrant → `AbortTransition` et retour au sortant ; `EmergencyFade` → volumes à 0 et decks stoppés.
- **Déterminisme** : rejouer la même séquence d'événements/observations deux fois donne exactement la même `Vec<AutoDjCommand>` (aucun `Instant::now()` ni `SystemTime` dans `library::auto_dj::step`).

### 7.3 Scénarios manuels (`docs/manual-tests.md`, section « Auto-DJ »)

| ID | Scénario | Attendu |
| --- | --- | --- |
| `MT-AUTODJ-01` | Crate de 5 morceaux analysés (beatgrid), durée illimitée, mode Auto | Enchaînement complet sans silence ni clic, sync audible, transiteur `TempoMatch` sur paires compatibles |
| `MT-AUTODJ-02` | File avec un morceau sans BPM et un morceau sans beatgrid | Dégradation en `Fade`, aucun blocage, raison affichée |
| `MT-AUTODJ-03` | Supprimer le fichier du prochain morceau pendant la lecture | Saut au candidat suivant, notice visible, set continue |
| `MT-AUTODJ-04` | `Prendre la main` (bouton puis `Échap`) pendant un fondu, puis `Reprendre` | Aucune coupure, Auto-DJ cesse immédiatement d'agir, sliders/volumes/pitch restaurés, reprise possible |
| `MT-AUTODJ-05` | `Pause` puis `Reprendre` en `Maj+Échap` | Decks en pause, reprise au même endroit puis suite de la file |
| `MT-AUTODJ-06` | `Fondu d'urgence` (`F9`) en pleine lecture | Fondu 1,5 s vers silence, decks arrêtés, état `Inactif` |
| `MT-AUTODJ-07` | Set de 30 min avec panneau Diagnostics ouvert | `0` xrun, `0` underrun, journal sans erreur, transitions terminées |
| `MT-AUTODJ-08` | Redémarrer l'application après configuration d'une crate + durée 60 min | Config et file restaurées, phase `Inactif`, rien ne démarre seul |
| `MT-AUTODJ-09` | Mapper `AutoDjTakeover` sur un bouton MIDI virtuel (MIDI Learn) | Prise de main via MIDI, binding persisté |
| `MT-AUTODJ-10` | Activer l'enregistrement WAV 24-bit pendant un Auto-DJ de 3 titres | Fichier sans drop, crête ≤ −0,3 dBFS, feuille `.cue` cohérente (si option L9) |

### 7.4 Critères mesurables d'acceptation

| Critère | Seuil |
| --- | --- |
| Cul/silence non planifié entre morceaux enchaînés (rendu simulé et écoute) | 0 ms (recouvrement ≥ 1 s, même en `Cut` grâce à l'ordre play → crossfader → stop) |
| Limiteur master | crête ≤ −0,3 dBFS sur 100 % des blocs, limiteur dernier étage |
| Budget temps réel | `Engine::render` : 0 allocation, 0 désallocation, 0 verrou, 0 log sur 1 000 blocs avec Auto-DJ actif |
| Latence de reprise manuelle | décision appliquée ≤ 1 tick UI (~16,7 ms) ; mesure pratique < 50 ms ; aucune écriture Auto-DJ après le tick de takeover |
| Sync | verrouillage `|erreur| ≤ 0,002 temps` (≈ 0,9 ms à 128 BPM) après pose des flags ; dérive simulée < 1 ms sur 60 s ; timeout 2 s → `Fade` |
| Robustesse | 3 échecs de chargement consécutifs → `Error` récupérable, jamais de panique ; fichier supprimé → saut ≤ 1 tick après détection |
| Déterminisme | même config + file + historique + seed + trace d'horloge → commandes identiques octet pour octet |
| Couverture | tests unitaires `library::auto_dj` et tests d'intégration `tests/auto_dj.rs` verts, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --all -- --check`, `cargo test --all-targets`, `cargo build --release` |

---

## 8. Risques, limites et validations impossibles localement

| Risque / limite | Impact | Mitigation / statut |
| --- | --- | --- |
| Latence réelle du périphérique non mesurée | La phase calculée sur `audible_position_frames` reste une estimation ; écart résiduel audible possible | Déjà limité dans `ARCHITECTURE.md` ; validation matérielle requise, critère < 1 ms à confirmer à l'oreille et à la mesure |
| Rampes de gain à 60 Hz | Pas de lissage par échantillon côté moteur : pas de gain toutes ~16,7 ms, risque de zipper noise sur les gros sauts | Pas de nouvelle logique callback dans ce projet ; en cas de gêne audible, lot dédié avec rampe atomique par bloc ou commande de fondu dans le moteur (ADR/revue nécessaires) |
| Différences de niveau entre morceaux | Saut de loudness audible entre pistes (pas de normalisation loudness dans le projet) | Limiteur protège la crête mais pas le niveau perçu ; option future de gain par piste normalisé ; à mentionner dans l'UI |
| BPM/beatgrid erronés (½/×2, première mesure fausse) | Sync à contretemps, fondu mal calé | Normalisation double/halftime, seuil de verrouillage, timeout → `Fade`, édition manuelle de la beatgrid ; test d'écoute obligatoire |
| Fichier modifié/supprimé, disque lent, clé USB retirée | Échec de préchargement ou underrun | Saut au candidat suivant, abandon de transition, `Error` récupérable |
| Machine en veille / fenêtre minimisée | Ticks UI suspendus, le morceau dépasse le point de sortie | Chemin d'urgence au réveil ; recommandation de désactiver la veille pendant un set |
| SQLite verrouillé par l'import en arrière-plan | Sélection/historique en échec | Worker renvoie `SelectionFailed`, repli sur la file en mémoire ; base indisponible → mode mémoire |
| Enregistrement simultané (`.cue`) | Marqueurs décalés si l'horodatage UI dérive | Option L9 basée sur la position de lecture/enregistrement publiée ; validation manuelle |
| Matériel audio (ASIO/JACK/WASAPI/CoreAudio), CPU de scène, 4 decks + effets | Non validable localement sans matériel et sans salle | Scénarios MT-AUTODJ-07 et `docs/manual-tests.md` phase 7 ; tests locaux uniquement simulés |
| YouTube Music / DRM / CGU | Pistes non téléchargées indisponibles hors ligne, pas de contournement | Piste traitée comme illisible ; respect des CGU et du cache local ; aucun changement |
| Légal / droits de diffusion | Un set automatique reste une diffusion soumise aux licences (SACEM/SOCAN/streaming) | Hors périmètre logiciel ; avertissement dans la doc, l'utilisateur reste responsable |
| Sécurité d'un set laissé sans surveillance | Panne, fichier corrompu, boucle, volume inattendu | Filet de sécurité limité (takeover, fondu d'urgence, limiteur) ; **ne pas laisser la sonorisation sans surveillance** ; prévoir playlist de secours et limiteur aval si équipement externe |
| CPU de l'analyse en préchargement | Analyse d'un long fichier lors du préchargement (thread séparé, mais CPU partagé) | Préchargement dès le début du morceau courant, timeout d'attente, dégradation `Fade` |
| Conflit entre Auto-DJ et gestes manuels | L'utilisateur touche un slider non détecté ou contraire à la rampe | Takeover implicite sur les contrôles surveillés ; documentation claire ; tableau des contrôles de secours |
| Modèles / dépendances | Aucune nouvelle dépendance prévue | Si `serde` dérivé ou crate de random était ajouté(e), ADR obligatoire (`AGENTS.md`) |

---

## 9. Questions ouvertes / décisions à valider

1. **Fin de file par défaut** : arrêt propre après fondu de sortie (`allow_loop = false`) ou bouclage infini (`true`) ? Le document propose arrêt par défaut, bouclage optionnel.
2. **Un seul bouton « Pause / Prendre la main » ou deux boutons distincts** (`Prendre la main` sans coupure + `Pause` avec silence) ? Le document propose deux boutons (et `Échap` = takeover, `Maj+Échap` = pause).
3. **Effet sonore de `Prendre la main`** : laisser le morceau courant continuer (proposé) ou mettre en pause immédiatement ? Et faut-il restaurer les réglages manuels mémorisés (proposé) ou conserver les valeurs de l'instant ?
4. **Mouvement manuel du crossfader/volume/pitch pendant l'Auto-DJ** : takeover implicite (proposé par défaut) ou ignoré jusqu'au bouton dédié ?
5. **Durée maximale par morceau** (`max_track_seconds = 360 s` par défaut) : utile pour les morceaux longs pendant un repos, mais coupe les morceaux longs intentionnellement ; à confirmer (ou `None` par défaut).
6. **Durée et cible du fondu d'urgence** : 1,5 s vers silence (proposé) ou bascule vers le morceau suivant / boucle de secours ? Réglable 0,5–5 s ?
7. **Après `TempoMatch`** : conserver le pitch du morceau entrant (proposé) ou revenir progressivement à 0 après la transition ?
8. **Échange de basses et courbe Smooth forcée** : activés par défaut (proposé) ou laisser les réglages manuels de l'utilisateur (courbe, EQ) intacts ?
9. **Clé stricte** : exclure les tonalités incompatibles en mode Smart (proposé : simple pénalité, exclusion optionnelle `strict_key`) ?
10. **Sélection « Smart » vs séquentielle par défaut** : le document propose séquentiel pour crate/playlist et Smart pour la file d'attente/historique ; à valider.
11. **Historique** : enregistrer aussi les lectures manuelles (hors Auto-DJ) dans `history` (actuellement `record_history` n'est jamais appelé) ou limiter à l'Auto-DJ ? Nécessaire pour que l'anti-répétition soit utile entre sessions.
12. **Exclusion karaoké** : ignorer par défaut les morceaux avec `.cdg` compagnon en mode Auto-DJ ?
13. **Enregistrement automatique** : proposer de démarrer/arrêter la prise master et la feuille `.cue` avec l'Auto-DJ (lot L9 séparé) ?
14. **Raccourcis clavier et MIDI** : `Échap`/`Maj+Échap`/`F9` conviennent-ils, et faut-il d'autres actions Lua (`autodj.toggle`, `autodj.takeover`) ?
15. **Rampes de gain 60 Hz** : accepter la granularité UI actuelle ou prévoir un lot moteur dédié (rampe de fondu temps réel) avant toute utilisation en club ?
