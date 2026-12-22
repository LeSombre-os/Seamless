# ADR-021 — Vérification automatique des licences en CI

- **Statut** : accepté
- **Date** : 2026-12-22
- **Décideurs** : agent de développement

## Contexte

`docs/licences.md` documente un audit manuel des dépendances (projet MIT, aucune licence GPL/AGPL/LGPL imposée). Toute mise à jour de `Cargo.lock` peut introduire une licence incompatible sans que la CI ne le détecte. `cargo-deny` et `cargo-about` ne sont pas installés dans l'environnement local.

## Décision

Ajouter `deny.toml` et `.github/workflows/license.yml`, fondés sur `EmbarkStudios/cargo-deny-action@v2` (cargo-deny 0.22.x, image officielle, aucun secret) avec `check licenses bans sources advisories`, `--all-features --locked` et Rust stable.

La liste blanche de `deny.toml` reprend les licences réelles de l'audit ; `MPL-2.0` (symphonia), `OFL-1.1` et `Ubuntu-font-1.0` (polices d'`eframe`) sont acceptées explicitement. `r-efi` et `self_cell` passent par les branches MIT/Apache-2.0 autorisées, sans exception GPL/LGPL.

`cargo-about` n'est pas activé : générer les notices exige un template et une configuration qui n'ont pas pu être validés localement ; la génération est reportée avant distribution.

## Alternatives évaluées

- **Audit manuel via `cargo metadata`** : simple mais non bloquant en CI.
- **`cargo install cargo-deny` dans le job** : compilation plus lente et non épinglée ; l'action fournit un binaire épinglé.
- **Job `cargo-about` immédiat** : configuration et template de notices à concevoir et vérifier ; hors du plus petit changement utile ici.

## Conséquences

- Toute licence hors liste blanche, dépendance wildcard, source inconnue ou vulnérabilité fait échouer la CI.
- `advisories` dépend du réseau (base RustSec) et peut échouer à la publication d'une nouvelle alerte sans changement de code ; `multiple-versions` est en avertissement.
- La validation locale de l'action GitHub n'est pas possible dans cet environnement : premier passage à confirmer après push sur `V2`.
- `cargo-about` et la génération des notices restent à faire avant distribution.

## Références

- `docs/licences.md`
- `deny.toml`
- `.github/workflows/license.yml`
- `docs/ADR-004-symphonia.md`
