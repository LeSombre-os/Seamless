# ADR-006 — Ring buffers lock-free avec rtrb

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : agent de développement

## Contexte

Le callback audio ne doit ni allouer, ni prendre de verrou, ni journaliser. Les données des platines et les commandes UI doivent traverser la frontière UI/audio sans blocage.

## Décision

Utiliser `rtrb 0.4.1`, un ring buffer SPSC lock-free. Chaque platine possède un producteur dans le thread de décodage et un consommateur dans le callback. Les commandes UI utilisent un second ring buffer (`EngineCommand`) drainé au début du callback. Le cue utilise un troisième ring buffer entre les deux streams.

## Alternatives évaluées

- **`crossbeam-channel`** : pratique mais peut allouer et n'offre pas la même garantie de capacité fixe.
- **`std::sync::mpsc`** : alloue et peut bloquer ; incompatible avec le callback.
- **`ringbuf`** : équivalent fonctionnel, mais `rtrb` est plus léger et déjà retenu par l'ADR-000.

## Conséquences

- Capacités fixées à la construction ; les saturations sont comptées par événement dans des compteurs atomiques (`deck_underruns`, `cue_overflows`, `cue_underruns`, `device_errors`) et ne bloquent jamais le callback.
- Un seul producteur et un seul consommateur par ring ; le décodeur n'écrit une trame stéréo que si deux emplacements sont libres, et le callback ne lit que des paires complètes.
- Le remplacement d'une source retire l'ancien `Consumer` du callback et le renvoie à l'UI par un ring de retrait, libéré hors temps réel ; aucun drop de ring buffer n'a lieu dans le callback.

## Références

- `docs/SPEC-V2.md` §2
- `src/deck/`, `src/audio/engine.rs`, `src/audio/backend.rs`
