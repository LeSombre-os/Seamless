# ADR-005 — Interface avec eframe/egui et rendu Glow

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : agent de développement

## Contexte

La Phase 1 demande deux platines, des formes d'onde colorisées, un crossfader et des contrôles de mixage, avec un rendu à au moins 60 FPS. La CI doit rester raisonnable sur trois OS.

## Décision

Utiliser `eframe 0.38.0` avec `egui` et le renderer **Glow (OpenGL)**. Les fonctionnalités par défaut de eframe sont désactivées pour éviter d'embarquer wgpu ; `glow`, `default_fonts`, `wayland` et `x11` sont activés. La forme d'onde est dessinée avec `egui::Painter`, sans dépendance de rendu supplémentaire.

Le MSRV du projet passe à **1.95**, imposé par eframe 0.38.

## Alternatives évaluées

- **wgpu** : meilleur contrôle GPU à long terme, mais dépendance et temps de compilation nettement plus élevés pour une UI de Phase 1.
- **UI web** : confortable à prototyper, mais ne respecte pas l'objectif de latence et de rendu natif.
- **Qt** : mature, mais intégration Rust et packaging plus lourds.

## Conséquences

- Une seule dépendance UI, compilation plus rapide que wgpu, rendu accéléré OpenGL.
- La waveform est un rendu 2D custom ; un moteur GPU dédié pourra être introduit en Phase 6 pour la vidéo.
- Le MSRV 1.95 est déclaré dans `Cargo.toml` ; `rust-toolchain.toml` suit `stable`. Un job CI dédié au MSRV reste à ajouter (amélioration Phase 2).

## Références

- `docs/SPEC-V2.md` §1.5
- `src/ui/`
