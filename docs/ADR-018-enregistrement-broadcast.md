# ADR-018 — Enregistrement maître (WAV/FLAC/MP3) et diffusion Icecast/Shoutcast

- **Date** : 2026-12-19
- **Statut** : accepté pour l'implémentation locale ; validations réelles et codecs additionnels différés
- **Contexte** : la Phase 6 exige un enregistrement maître WAV 24-bit, MP3 320 kbit/s
  et FLAC, une feuille `.cue`, ainsi qu'un client de diffusion Icecast/Shoutcast.
  Le projet est sous licence MIT et n'accepte que des dépendances compatibles MIT,
  documentées par un ADR. Le callback audio ne doit ni allouer, ni faire d'I/O,
  ni prendre de verrou.

## Décision

1. Les prises master sont des `rtrb::Producer<f32>` préalloués, alimentés par le
   moteur après le limiteur brickwall (stéréo entrelacée). Le nombre de prises est
   fixé (`MASTER_TAP_COUNT = 2`) et les commandes d'attache/détachement passent par
   le ring de commandes existant ; les producteurs retirés sont libérés hors
   callback (`retire_taps` / `drain_retired`).
2. L'encodage s'exécute dans des threads dédiés (`src/audio/record.rs` et
   `src/broadcast.rs`) qui lisent les prises et écrivent les fichiers ou la socket.
   `RecordingSession::finish` / `BroadcastSession::finish` désactivent la prise,
   attendent brièvement l'acquittement de détachement par le callback, drainent le
   tampon puis finalisent le fichier ou ferment la connexion.
3. Dépendances directes optionnelles, activées par les features `record`,
   `broadcast` et `phase6` (feature par défaut via `app`) :
   - `hound 3.5.1` — Apache-2.0 (WAV 24-bit) ;
   - `flacenc 0.5.1` — Apache-2.0 (`default-features = false`, encodage FLAC) ;
   - `chelys-mp3 0.0.4` — MIT (encodage MP3 320 kbit/s CBR).
   Apache-2.0 et MIT sont des licences permissives compatibles avec un projet MIT ;
   aucune dépendance GPL/AGPL n'est introduite.
4. La diffusion utilise `std::net::TcpStream` et un en-tête HTTP `PUT` minimal avec
   `Authorization: Basic` (encodage base64 local) et les en-têtes `icy-*` attendus
   par Icecast et Shoutcast. Aucun client HTTP supplémentaire n'est ajouté.
5. Limite connue : `flacenc` accumule les échantillons en mémoire puis encode à
   l'arrêt (`shortcut:` commenté dans `src/audio/record.rs`). Une session très
   longue peut consommer beaucoup de RAM ; un encodage FLAC par blocs sera requis
   avant un usage de production prolongé. La diffusion se limite à HTTP en clair
   (pas de TLS) ; un proxy inverse ou une évolution ultérieure sera nécessaire si
   TLS est exigé.

## Conséquences

- L'enregistrement et la diffusion sont testés hors matériel avec des fichiers
  temporaires et un serveur Icecast mocké (`tests/phase6.rs`) ; le callback reste
  sans allocation (`tests/no_alloc.rs`).
- Restent `[ ]` : écoute réelle d'un flux Icecast/Shoutcast, auth/métadonnées sur
  serveur réel, capture OBS, stabilité longue durée, TLS et encodage FLAC streaming.
  Voir `docs/phase-6-todo.md` et `docs/manual-tests.md` (MT-P6-01/02).
