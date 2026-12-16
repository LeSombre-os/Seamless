# ADR-009 — Signalsmith Stretch pour le time-stretch et le Key Lock

- **Statut** : accepté
- **Date** : 2026-12-15
- **Décideurs** : utilisateur, agent de développement
- **Remplace** : choix initial RubberBand de `docs/SPEC-V2.md`

## Contexte

La Phase 2 exige un time-stretch de qualité pour le Key Lock, le pitch indépendant, le brake et le scratch. La spécification cite RubberBand. La crate Rust `rubberband` et la bibliothèque RubberBand sont sous **GPL-2.0-or-later**, incompatible avec la licence MIT de Seamless sans changer la licence du produit.

## Décision

Utiliser **Signalsmith Stretch 0.1.3** (`signalsmith-stretch`), sous licence **MIT**, via son wrapper C++.

- Le worker de stretch tourne **hors du callback audio**, dans un thread par deck.
- Le callback ne fait que consommer un ring de lecture prérempli ; aucune allocation, aucun lock, aucune I/O.
- Le worker reçoit le taux cible par `PlaybackControl`, applique `set_transpose_factor` et publie son taux réel.
- Les buffers Signalsmith sont préalloués au démarrage du worker.
- Miri ne couvre pas cette crate (FFI C++) ; les sanitizers ASan/TSan tournent avec `--features audio`.

## Conséquences

- La déviation de la SPEC est assumée et documentée ici.
- La qualité de stretch dépend de Signalsmith ; les tests mesurent la fréquence dominante à ±5 cents sur une sinusoïde.
- Le build ajoute une compilation C++ (via `cc`) ; la CI Linux doit conserver un compilateur C++.
- Un ADR de remplacement sera nécessaire si Signalsmith ne tient pas les critères de qualité ou de latence.
