# ADR-007 — Analyse spectrale avec rustfft

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : agent de développement

## Contexte

L'analyse BPM, la tonalité et la forme d'onde fréquentielle nécessitent une FFT performante, hors du callback audio.

## Décision

Utiliser `rustfft 6.4.1` pour les FFT de l'analyse offline. Les tailles sont fixées (1024 pour le flux spectral/BPM, 4096 pour le chromagramme) et les buffers sont alloués une seule fois par analyse. Aucun objet rustfft n'est utilisé dans le callback.

## Alternatives évaluées

- **Implémentation FFT maison** : pédagogique mais risquée et lente.
- **`realfft`** : adapté aux signaux réels, mais rustfft couvre le besoin et évite une dépendance supplémentaire.

## Conséquences

- Analyse déterministe et testable sur signaux synthétiques.
- Le coût CPU reste hors du chemin temps réel ; un thread dédié est utilisé par l'UI.
- La précision BPM/tonalité dépend des paramètres spectraux et devra être validée sur un corpus réel en Phase 2.

## Références

- `docs/SPEC-V2.md` §1.4
- `src/analysis/`
