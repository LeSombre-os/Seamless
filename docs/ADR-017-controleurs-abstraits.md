# ADR-017 — Contrôleurs abstraits et backend virtuel

- **Date** : 2026-12-19
- **Statut** : accepté pour le backend virtuel ; backends matériels différés
- **Contexte** : la Phase 5.1 demande l'énumération MIDI (`midir`) et HID
  (`hidapi`), un mapping JSON versionné, MIDI Learn, LED feedback et écrans
  jogwheel. La CI Linux n'installe pas `libudev`, aucun contrôleur physique
  n'est disponible et le projet n'accepte que des dépendances MIT documentées.

## Décision

1. Définir des traits abstraits :
   - `MidiBackend` (`list_ports`, `open`, `poll`, `send`) et `MidiInput` ;
   - `HidBackend` (`list_devices`, `open`, `poll_reports`) et `HidInput`.
2. Fournir `VirtualMidiBackend` et `VirtualHidBackend` en mémoire (files
   partagées) pour les tests, l'UI et un contrôleur DDJ-400 virtuel.
3. Ne pas ajouter `midir`, `hidapi` ni `ort` aux dépendances par défaut. Un
   backend matériel réel implémentera les traits dans un module isolé, avec un
   ADR décrivant la dépendance, la licence, les prérequis système (`libudev`
   sous Linux, SDK éventuel) et les tests manuels.
4. Le mapping JSON (`version: 1`) est local, chargé/sauvegardé par `serde_json`
   déjà présent sous `library`, et rechargé à chaud (`reload_if_changed`).
   MIDI Learn arme une action, lie le prochain message et persiste le mapping.
5. Les trames d'écrans jogwheel sont des formats locaux documentés pour
   Pioneer, Denon et Numark ; elles ne prétendent pas reproduire les protocoles
   propriétaires réels.

## Conséquences

- Les tests et l'UI fonctionnent sans matériel ni bibliothèque native HID.
- Le DDJ-400 virtuel est couvert de bout en bout (`tests/controller_phase5.rs`).
- Matériel réel, LEDs/écrans physiques, latence et protocoles constructeurs
  restent `[ ]` dans `docs/phase-5-todo.md`.
