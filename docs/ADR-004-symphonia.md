# ADR-004 — Décodage audio avec symphonia

- **Statut** : accepté
- **Date** : 2026-12-14
- **Décideurs** : agent de développement

## Contexte

Les platines doivent lire MP3, WAV, FLAC, AIFF, OGG/Vorbis et AAC/M4A sans bloquer le callback audio. Le décodeur doit rester portable et ne pas imposer FFmpeg sur les trois OS.

## Décision

Utiliser `symphonia 0.6.1` avec la fonctionnalité `all`. Le décodage se fait dans un thread dédié (`seamless-decode`) qui pousse des trames stéréo f32 dans un ring buffer `rtrb`, uniquement quand deux emplacements sont libres. Un rééchantillonneur linéaire à état adapte le taux source au taux du périphérique avant l'écriture dans le ring.

Le fichier est ouvert et le décodeur créé dans le thread appelant, puis déplacé dans le thread de décodage ; les objets Symphonia utilisés sont `Send + Sync`. Toute erreur de fichier remonte en `DecodeError` et ne provoque pas de panique.

## Alternatives évaluées

- **FFmpeg/ffprobe** : couverture maximale, mais dépendance système lourde et packaging complexe.
- **GStreamer** : puissant, mais surdimensionné pour la Phase 1 et difficile à embarquer.

## Conséquences

- Aucune dépendance système pour le décodage ; les formats sont couverts par une bibliothèque Rust.
- `symphonia` et ses crates satellites sont sous MPL-2.0 (copyleft faible au niveau fichier, compatible avec le projet MIT tant que leurs fichiers ne sont pas modifiés) ; audit complet dans `docs/licences.md`.
- Le rééchantillonnage linéaire est volontairement simple en Phase 1 ; un rééchantillonneur de qualité sera nécessaire pour le pitch/time-stretch en Phase 2.
- L'analyse utilise `analyze_file`, un accumulateur streaming par blocs : elle ne conserve ni la piste entière ni les échantillons, seulement l'enveloppe d'attaques, le chromagramme, les pics de forme d'onde et les compteurs. `decode_file` reste disponible pour les tests et les fichiers courts, pas pour l'analyse UI.
- Les formats autres que WAV ne sont pas couverts par un fixture automatisé en Phase 1 : MP3, FLAC, AIFF, OGG et AAC sont activés par `symphonia` mais relèvent des tests manuels (`MT-P1-02`).
- Le rééchantillonnage linéaire peut produire des artefacts sur les transitoires ; qualité suffisante pour la Phase 1, à remplacer avec le time-stretch.
- La lecture de flux protégés par DRM n'est pas prise en charge.

## Références

- `docs/SPEC-V2.md` §1.2
- `src/audio/decode.rs`
