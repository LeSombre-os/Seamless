# ADR-008 — WAV de test avec hound

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : agent de développement

## Contexte

Les tests de décodage et de lecture doivent générer des fichiers WAV déterministes sans committer de binaires audio.

## Décision

Utiliser `hound 3.5.1` uniquement en `dev-dependencies` pour écrire les fixtures WAV des tests d'intégration.

## Alternatives évaluées

- **Fixtures WAV commitées** : plus simples, mais alourdissent le dépôt et rendent les tests moins lisibles.
- **Écriture manuelle de l'en-tête RIFF** : inutilement fragile.

## Conséquences

- Aucun impact sur le binaire de production.
- Les tests créent leurs fichiers dans le répertoire temporaire et les suppriment.

## Références

- `tests/decode.rs`
