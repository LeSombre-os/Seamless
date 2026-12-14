# ADR-001 — Stratégie de dépôt V2

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : utilisateur, agent de développement

## Contexte

Le dépôt `LeSombre-os/Seamless` contient déjà la v1.2.1, une application Python stable et testée. La V2 change de stack et de périmètre. L'utilisateur a demandé de créer une nouvelle branche `V2` et d'y placer tout le nouveau code. Cette stratégie correspond à l'**option R2** de la spécification, avec une branche nommée `V2` au lieu de `feat/v2-virtualdj-clone`.

## Décision

1. La branche `main` reste la v1.2.1 stable. Aucun push direct sur `main`.
2. Une branche `V2` est créée depuis `main`. Tout le développement V2 y est poussé.
3. La v1.2.1 est archivée dans `legacy/v1.2.1/` sur `V2` pour référence ; `main` n'est pas modifiée.
4. Le nouveau projet Rust occupe la racine de `V2`.
5. Une PR `V2` → `main` est ouverte à la fin de chaque phase validée, ou au plus tard à la fin du projet si l'utilisateur préfère poursuivre sur `V2` ; aucun push direct sur `main` dans tous les cas.
6. Chaque phase se termine par : tests verts → CI verte → push sur `V2` → validation utilisateur.
7. Les tags de version seront créés sur `V2` ou sur `main` après fusion, jamais sans validation.

## Conséquences

- La v1.2.1 reste accessible et déployable depuis `main`.
- Les diffs de `V2` sont propres : le code Python archivé n'est pas mélangé au nouveau projet.
- La branche `V2` est longue durée ; les pushes fréquents permettent de garder l'historique et la CI à jour.
- Une protection de branche sur `main` est recommandée (interdiction du force-push et des pushes directs) dès que l'utilisateur le souhaite.

## Références

- `docs/SPEC-V2.md` §0.4 à §0.6
- `docs/AUDIT-DEPOT.md`
