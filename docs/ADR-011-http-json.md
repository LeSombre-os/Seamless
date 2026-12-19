# ADR-011 — HTTP et JSON pour MusicBrainz, YouTube Music et OAuth

- **Statut** : accepté
- **Date** : 2026-12-19
- **Décideurs** : utilisateur, agent de développement

## Contexte

La Phase 3 doit interroger MusicBrainz/Cover Art Archive pour les pochettes et
l'API YouTube Data v3 pour la recherche, les playlists et l'échange de tokens
OAuth. Les appels réseau doivent rester hors du callback audio, être testables
sans réseau et ne pas imposer OpenSSL système.

## Décision

Utiliser **`ureq 2.12.1`** (`default-features = false`, feature `tls`) et
**`serde_json 1.0.157`**, tous deux sous licence **MIT OR Apache-2.0**, derrière
la feature Cargo optionnelle `library`.

- `src/library/http.rs` définit le trait `HttpTransport` et l'implémentation
  `UreqHttp` (agent avec timeouts). Les tests utilisent des transports simulés.
- MusicBrainz, Cover Art Archive, OAuth Google et YouTube Data passent par ce
  trait ; aucun appel réseau n'est effectué au démarrage de l'UI ni dans le
  callback audio.
- Les réponses JSON sont lues avec `serde_json` sans modèle sérialisé inutile.

## Conséquences

- Compilation de `rustls`/`ring` avec `ureq`, sans dépendance OpenSSL système.
- Les tests automatisés vérifient les requêtes et réponses mockées ; un accès
  réel à MusicBrainz, Google OAuth et YouTube Music reste à valider manuellement.
- Les pochettes MusicBrainz/Cover Art Archive sont fail-safe : une erreur réseau
  devient un avertissement d'import et n'empêche pas l'ajout du morceau.
