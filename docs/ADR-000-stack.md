# ADR-000 — Choix de la stack V2

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : utilisateur, agent de développement

## Contexte

Seamless v1.2.1 est une application Python/FastAPI avec un moteur audio basé sur des pipes ffmpeg et une UI web. Elle répond au besoin « soirée autonome » mais ne permet pas d'atteindre les objectifs de la V2 : latence < 10 ms, callback audio temps réel strict, deux sorties simultanées, time-stretch temps réel, stems IA, contrôleurs matériels, DVS, vidéo et broadcast.

La cible est un logiciel de DJing professionnel, utilisable en club, sur Windows, macOS et Linux, avec un niveau de finition production et une CI verte sur les trois OS.

## Décision

La V2 est développée en **Rust stable** (édition 2021), avec un découpage progressif en modules et, si nécessaire, en crates.

Dépendances prévues, à introduire phase par phase avec un ADR dédié :

| Domaine | Crates candidates |
| --- | --- |
| Sortie audio / devices | `cpal` |
| Time-stretch / pitch | `rubberband` |
| UI | `egui` + `wgpu` |
| Stems IA | `ort` (ONNX Runtime) |
| Bibliothèque | `rusqlite` |
| Contrôleurs | `midir`, `hidapi` |
| Décodage audio | `symphonia` |
| Scripting | `mlua` (Lua sandboxé) |

La Phase 0 n'ajoute aucune dépendance : le crate `seamless` contient uniquement le socle de compilation et de tests.

## Conséquences

### Positives

- Sécurité mémoire et concurrence vérifiées par le compilateur ; moins de risque d'UB dans le thread audio.
- Bonne portabilité Windows/macOS/Linux avec un seul code source.
- Outillage intégré : `cargo fmt`, `clippy`, tests, sanitizers nightly, Miri.
- Écosystème mature pour l'audio (`cpal`), l'UI GPU (`wgpu`), SQLite (`rusqlite`) et les contrôleurs (`midir`, `hidapi`).

### Négatives et risques

- L'écosystème VST3/AU est moins mature qu'en C++ ; le support VST3/AU devra être validé par un spike en Phase 4.
- Certaines briques (RubberBand, ONNX Runtime) sont des bibliothèques C/C++ liées via FFI : leur packaging multiplateforme demandera du travail.
- La vidéo et le karaoké demanderont des intégrations FFmpeg/GPU spécifiques en Phase 6.
- Le recrutement/la contribution externe C++ est plus habituel dans l'audio professionnel ; la documentation devra compenser.

## Alternatives évaluées

- **Option A — C++20 + JUCE 7+** : la plus proche de l'écosystème DJ/VST, mais plus coûteuse en discipline mémoire et en outillage CI (sanitizers, packaging).
- **Option C — Python + sounddevice + PyQt6** : rapide à prototyper, mais latence insuffisante et interdit en production Phase 1 par la spécification.

## Références

- `docs/SPEC-V2.md` §1.1 et §2
- `docs/ARCHITECTURE.md`
