# ADR-015 — Hôte VST3/AU et licence JUCE

- **Date** : 2026-12-19
- **Statut** : différé, non implémenté
- **Contexte** : la spec Phase 4.1 mentionne VST3/AU via JUCE (sandbox VST3).
  Le projet impose des dépendances MIT uniquement ; JUCE n'est pas sous licence
  MIT. Aucun SDK Steinberg ni aucun plugin réel n'est disponible dans
  l'environnement de développement/CI.

## Décision

Ne pas ajouter JUCE ni de dépendance GPL/commercial. Les 15 effets internes et
la chaîne 3 slots/deck + 3 master restent la mise en œuvre Phase 4.1. Un pont
sandboxé pour plugins natifs devra faire l'objet d'un choix de licence
compatible MIT et d'un ADR dédié avant toute intégration.

## Conséquences

- VST3/AU sandboxé reste `[ ]` dans `docs/phase-4-todo.md`.
- Aucune allocation ni appel externe n'est introduit dans le callback.
