# ADR-012 — Empreintes, encodage et aléa pour l'import et OAuth

- **Statut** : accepté
- **Date** : 2026-12-19
- **Décideurs** : utilisateur, agent de développement

## Contexte

L'import de bibliothèque doit détecter les doublons par empreinte de fichier,
OAuth PKCE doit produire un vérificateur aléatoire et un défi SHA-256 encodé en
base64url. Ces primitives sont nécessaires uniquement dans la feature `library`
et ne doivent jamais être appelées dans le callback audio.

## Décision

Utiliser les crates RustCrypto suivantes, sous licence **MIT OR Apache-2.0**,
derrière la feature `library` :

- **`sha2 0.10.9`** pour SHA-256 (empreinte des fichiers, défi PKCE) ;
- **`base64 0.22.1`** pour l'encodage base64url sans padding ;
- **`rand 0.8`** (`0.8.8` verrouillé dans `Cargo.lock`) pour le vérificateur PKCE et les valeurs aléatoires d'API.

## Conséquences

- Aucune dépendance C ou OpenSSL pour ces primitives.
- Les tests de l'import et d'OAuth utilisent des valeurs déterministes/mockées ;
  la qualité d'un flux OAuth réel reste à valider manuellement.
- SHA-256 sert à la déduplication ; il ne remplace pas une comparaison audio
  perceptuelle qui pourra être ajoutée ultérieurement.
