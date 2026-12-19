# ADR-013 — Chiffrement local des tokens OAuth et du cache

- **Statut** : accepté
- **Date** : 2026-12-19
- **Décideurs** : utilisateur, agent de développement

## Contexte

La Phase 3 exige des tokens OAuth stockés de manière chiffrée (compatible
libsodium) et un cache local YouTube Music chiffré AES-GCM, sans jamais exposer
les secrets à l'interface ou au callback audio. Une dépendance C libsodium
compliquerait les builds Windows/macOS/Linux ; le projet privilégie des crates
Rust maintenues sous licence MIT/Apache-2.0.

## Décision

Utiliser **`crypto_secretbox 0.1.1`** et **`aes-gcm 0.10.3`**, sous licence
**MIT OR Apache-2.0**, derrière la feature `library` :

- **OAuth** : `XSalsa20Poly1305` de `crypto_secretbox`, compatible avec
  `crypto_secretbox_easy` de libsodium (nonce 24 octets aléatoire stocké avec le
  chiffré dans `oauth_tokens`). La clé 32 octets est fournie par l'appelant et
  n'est jamais stockée en base.
- **Cache YouTube Music** : `Aes256Gcm` avec nonce 12 octets aléatoire stocké
  dans `cache_entries` ; la clé 32 octets est fournie par l'appelant.
- Les altérations de chiffré ou les mauvaises clés renvoient
  `LibraryError::Crypto` sans paniquer.

## Conséquences

- Aucune bibliothèque système à installer ; le comportement est testé en
  mémoire et sur fichier SQLite.
- La protection de la clé maîtresse (trousseau OS ou mot de passe utilisateur)
  reste à brancher dans l'UI/configuration ; sans elle, la clé doit être fournie
  par l'appelant.
- Les échanges OAuth/API réels et le chiffrement de secrets réels ne sont pas
  vérifiés par les tests mockés.
