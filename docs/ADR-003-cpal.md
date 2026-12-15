# ADR-003 — Sortie audio avec cpal

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : agent de développement

## Contexte

La Phase 1 exige deux sorties simultanées (master et cue), une latence inférieure à 10 ms, un callback sans allocation et les backends ASIO, CoreAudio, ALSA et JACK.

## Décision

Utiliser `cpal 0.18.2` pour l'accès aux périphériques et aux callbacks. La Phase 1 ouvre deux streams de sortie : le stream master possède le moteur et pousse le cue dans un ring buffer `rtrb` ; le stream cue consomme ce ring. Les formats acceptés sont f32 ; le cue doit être stéréo et partager le taux d'échantillonnage du master.

Les backends sont sélectionnés par `cpal::HostId`. Les fonctionnalités `asio` et `jack` sont optionnelles : ASIO requiert le SDK Steinberg et n'est donc pas compilé par la CI par défaut. JACK est compilé lorsqu'il est demandé.

## Alternatives évaluées

- **JUCE 7** : très complet, mais impose C++ et un autre modèle de build.
- **CoreAudio/ALSA directs** : plus de contrôle, mais trois implémentations à maintenir dès la Phase 1.
- **WASAPI direct** : insuffisant pour macOS et Linux.

## Conséquences

- Un seul code de callback portable ; les erreurs de stream alimentent device_errors, les xruns de callback xruns, sans log dans le callback.
- ASIO doit être validé manuellement avec le SDK et un pilote réel ; la CI couvre WASAPI, CoreAudio et ALSA.
- Le buffer reste celui proposé par le périphérique en Phase 1 ; le choix 64/128/256 frames sera exposé et mesuré avec le matériel en Phase 2.
- Le cue exige le même taux que le master ; un rééchantillonnage cue sera ajouté si le matériel l'impose.

## Références

- `docs/SPEC-V2.md` §1.1 et §2
- `src/audio/backend.rs`
