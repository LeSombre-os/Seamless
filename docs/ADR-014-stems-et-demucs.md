# ADR-014 — Pipeline Stems et place de Demucs ONNX

- **Date** : 2026-12-19
- **Statut** : accepté pour le pipeline local ; séparateur neuronal différé
- **Contexte** : Phase 4.3 exige une séparation 4 bus (Vocals, Drums, Bass,
  Other), des fenêtres de 2 s avec chevauchement de 0,5 s, un mixage EQ/filtre/
  volume par stem et Demucs v4 `htdemucs` via ONNX Runtime.

## Décision

1. Le pipeline temps réel local est implémenté en Rust pur dans
   `src/audio/stems.rs` : configuration validée, fenêtrage OLA Hann 2 s / 0,5 s,
   4 bus stéréo, `StemSeparator` abstrait et `StemsMixer` préalloué (EQ 3 bandes,
   filtre bipolaire, gain, mode Stems EQ).
2. Un séparateur déterministe de repli (`BandSplitSeparator`) permet les tests
   automatisés et les démonstrations hors ligne. Il n'est pas présenté comme de
   l'IA.
3. Demucs v4 `htdemucs`, le modèle Git LFS et ONNX Runtime ne sont pas ajoutés
   aux dépendances par défaut : le modèle est volumineux, ONNX Runtime ajoute
   une bibliothèque native (GPU/CPU) et la CI n'a ni modèle ni GPU. Toute
   intégration devra implémenter `StemSeparator` dans un adaptateur isolé,
   rester hors du callback audio et faire l'objet d'un ADR complémentaire.

## Conséquences

- Les tests automatisés couvrent la reconstruction OLA (SNR > 40 dB sur signal
  synthétique), les 4 bus, le mixage et les paramètres.
- La séparation réelle SNR > 40 dB sur 30 s, le débit ≥ 1× temps réel et la
  qualité d'écoute restent `[ ]` dans `docs/phase-4-todo.md`.
