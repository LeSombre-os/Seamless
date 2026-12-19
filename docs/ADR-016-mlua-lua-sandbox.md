# ADR-016 — Lua 5.4 sandboxé avec `mlua`

- **Date** : 2026-12-19
- **Statut** : accepté
- **Contexte** : la Phase 5.2 exige un interpréteur Lua 5.4 sandboxé pour des
  scripts de mapping contrôleur, avec quota d'instructions et API deck/fx/sampler.
  La règle projet impose des dépendances MIT uniquement et un ADR pour toute
  dépendance externe.

## Décision

Ajouter `mlua = "0.12.3"` en dépendance optionnelle de la feature
`controllers`, avec `default-features = false` et les features `lua54` et
`vendored`. `mlua` est sous licence MIT ; la feature `vendored` compile Lua
5.4 depuis les sources fournies par `lua-src` (MIT), ce qui évite toute
dépendance système à une bibliothèque Lua préinstallée.

## Sandbox et intégration

- `LuaSandbox::new` crée un état Lua neuf et retire les globals dangereux :
  `os`, `io`, `package`, `debug`, `dofile`, `loadfile`, `load`, `require`,
  `coroutine` et `string.dump`.
- Seules les tables `deck`, `fx` et `sampler` sont ajoutées au global, avec des
  fonctions bornant indices et valeurs.
- Un hook appelé toutes les 1 000 instructions compte les instructions et
  renvoie une erreur de runtime au-delà de la limite configurée (minimum
  1 000), ce qui interrompt les boucles infinies.
- Les callbacks Lua n'appellent jamais le callback audio : ils accumulent des
  `ScriptAction` dans un tampon mémoire, consommées ensuite hors temps réel
  par l'UI/le moteur.

## Conséquences

- Les tests vérifient l'absence des globals dangereux, l'arrêt d'une boucle
  infinie et le mapping d'événements contrôleur virtuels vers des actions.
- La compilation de Lua via `vendored` ajoute un coût de build C ; `mlua`
  reste hors des features par défaut `audio`/`library`/`ui` et n'entre que
  dans `controllers`/`app`.
- Aucune garantie de performance ou de compatibilité avec des scripts réels
  n'est mesurée sur matériel ; cela reste à valider manuellement.
