# Audit du dépôt — Seamless v1.2.1

- **Dépôt** : <https://github.com/LeSombre-os/Seamless>
- **Remote** : `origin` (fetch et push)
- **Branche auditée** : `main`
- **Commit** : `341929b62850c06c00ba14b35fd810848a1fd7ec` — `v1.2.1`, 30 novembre 2026 (21:33:12 +0100)
- **Date de l'audit** : 14 décembre 2026
- **Périmètre** : lecture seule du code, des tests et de la documentation du commit ci-dessus. Aucune installation, aucune exécution de la suite pytest, aucun test avec un device audio réel.

## 1. Identité et état du dépôt

| Élément | Valeur vérifiée |
| --- | --- |
| Fichiers suivis dans `341929b` | 50 |
| Branche `main` | `341929b` — `v1.2.1` |
| Branche `V2` au moment de l'audit | `341929b`, identique à `main` |
| Dossier `legacy/v1.2.1/` | 49 fichiers (la licence reste à la racine) |
| Licence | MIT (`LICENSE`) |

Le commit `341929b` est le dernier de la lignée `v1.1` → `v1.2` → `v1.2.1`. La branche `V2` a été créée depuis ce commit ; le nouveau projet Rust vit à la racine et l'ancien code est déplacé dans `legacy/v1.2.1/`.

## 2. Structure de la v1.2.1

```text
Seamless/
├── app/
│   ├── __init__.py
│   ├── engine.py        # moteur : mixage, crossfade, cues, ducking, beat sync (atempo)
│   ├── beats.py         # BPM / grille par enveloppe RMS 100 Hz (numpy), cache + data/beats.json
│   ├── prep.py          # pré-analyse de fond (4 prochaines pistes + courante), thread daemon
│   ├── library.py       # dossiers virtuels persistés (data/library.json), fichiers intacts
│   ├── output_alsa.py   # sortie ALSA native (Linux, ctypes)
│   ├── output_sd.py     # sortie sounddevice (Windows / macOS)
│   ├── server.py        # FastAPI : API JSON, SSE, fichiers statiques
│   ├── state.py         # persistance de session (data/state.json, écriture atomique)
│   ├── queue_rules.py   # règles pures de la file auto (sans I/O)
│   ├── ytdl.py          # téléchargement YouTube via yt-dlp (2 jobs max)
│   └── static/          # UI vanilla : index.html, app.js, style.css, icon.png
├── tests/               # 8 fichiers pytest headless
├── docs/                # CONTRATS.md, V1.2_CONTRAT.md, INSTALLATION.md, PORTABILITE.md, captures
├── setup.sh / setup.ps1
├── lancer.sh / lancer.ps1 / lancer.vbs
├── stop.sh / stop.ps1
├── installer.sh / installer.ps1
├── requirements.txt / requirements-asr.txt
├── README.md
├── AGENTS.md
└── LICENSE
```

Le module `app/prep.py` fait partie de l'archive bien qu'il soit parfois omis des résumés de structure : il assure la pré-analyse BPM des pistes à venir dans un thread daemon.

## 3. Dépendances et prérequis

`requirements.txt` n'épingle aucune version :

| Dépendance | Rôle | Remarque |
| --- | --- | --- |
| `numpy` | analyse BPM, enveloppe RMS | pas de `librosa` (interdit en v1) |
| `fastapi` | API HTTP et SSE | |
| `uvicorn[standard]` | serveur ASGI | |
| `yt-dlp` | téléchargement YouTube | appelé en sous-processus |
| `pytest` | tests | |
| `httpx` | tests `TestClient` (multipart) | |
| `sounddevice` | sortie audio Windows/macOS | marqueur `sys_platform != "linux"` |

Prérequis externes :

- **Python 3.10+** (3.12 recommandé).
- **`ffmpeg` et `ffprobe`** dans le `PATH` : décodage audio, métadonnées et filtre `atempo`.
- **Linux** : ALSA (`libasound2` / `libasound2t64`), backend natif chargé via `ctypes` (`app/output_alsa.py`).
- **Windows / macOS** : PortAudio via `sounddevice`.
- **Optionnel** : `requirements-asr.txt` (`faster-whisper`, environ 200 Mo) pour les sous-titres, jamais requis en lecture.

## 4. Tests

- **138 tests pytest headless** annoncés par `legacy/v1.2.1/README.md` et `legacy/v1.2.1/AGENTS.md`.
- **136 tests hors Linux** : les 2 cas du backend ALSA sont désélectionnés par `-k "not alsa"`, car `libasound.so.2` est chargée à l'import.
- **Aucun device audio réel** n'est requis : `tests/test_output.py` remplace les backends par des modules factices via `monkeypatch`.
- `ffmpeg` / `ffprobe` restent nécessaires pour générer et décoder les WAV synthétiques.
- Le décompte de 138 est celui annoncé par la documentation de la v1.2.1 ; la suite **n'a pas été réexécutée** pendant cet audit, faute d'installation autorisée.

## 5. Forces constatées

| Force | Preuve dans l'archive |
| --- | --- |
| Application stable et couverte | 138 tests headless, architecture simple, erreurs de décodage traitées en skip + événement |
| Objectif « zéro silence » | cues détectés à −35 dBFS, fondus d'entrée/sortie de 220 ms, jamais de coupure sèche |
| Crossfade complet | 2 à 16 s, 4 courbes (linéaire, égal-puissance, douce, coupe), rampes de gain de 100 ms |
| Beat sync par `atempo` | BPM et grille estimés par enveloppe RMS, piste entrante calée, repli si confiance insuffisante |
| Ducking | baisse du master à 25 % avec rampe, pilotage clavier |
| Reprise après crash | `data/state.json` en écriture atomique, proposition de reprendre piste, position, file et réglages |
| Imports et YouTube | import local avec détection de doublons, téléchargement `yt-dlp` limité à 2 jobs |
| UI autonome | HTML/CSS/JS vanilla, aucun CDN, SSE pour l'état temps réel |
| Dossiers virtuels | classement persisté dans `data/library.json`, aucun fichier déplacé sur le disque |

## 6. Écarts avec les exigences V2

| Domaine | v1.2.1 | Exigence V2 | Conséquence |
| --- | --- | --- | --- |
| Moteur audio | pipes `ffmpeg`, écriture bloquante, Python | callback Rust temps réel, lock-free, zéro allocation | réécriture complète |
| Devices | une sortie (ALSA ou sounddevice) | `MasterDevice` + `CueDevice` simultanés | nouveau backend |
| Latence | non garantie, adaptée à la soirée | < 10 ms, zéro xrun sur 10 min | non atteignable en Python |
| Persistance | JSON (`state.json`, `library.json`, `beats.json`, `cues.json`) | SQLite versionné + migrations | nouveau schéma |
| Analyse | BPM / grille RMS | BPM, tonalité Camelot, beatgrid éditable, énergie | extension |
| UI | web, waveform Canvas 2D | UI GPU ≥ 60 FPS, colorisation fréquentielle | réécriture |
| Fonctions DJ | crossfade, sync, ducking, file | EQ/filtres, hot cues, loops, effets, sampler, 4 platines | à développer |
| Stems IA | absent | Demucs ONNX, 4 bus, temps réel | à développer |
| Matériel | absent | MIDI/HID, MIDI Learn, Lua, DVS | à développer |
| Vidéo / broadcast | absent | rendu GPU, karaoké, Icecast/Shoutcast | à développer |
| CI | `.github/` absent du commit `341929b` | matrice 3 OS + sanitizers + Miri | à ajouter en Phase 0 |
| Hygiène Git | `.gitignore` absent du commit `341929b` | builds, secrets et données locales ignorés | à ajouter en Phase 0 |

Le README de la v1.2.1 mentionne `.github/` et `.gitignore`, mais **aucun des deux n'est présent dans l'arbre du commit `341929b`**. C'est un écart documentaire à corriger côté V2, pas une régression fonctionnelle.

## 7. Stratégie de dépôt retenue

Conformément à `docs/ADR-001-strategie-depot.md` (variante de l'option R2 de la spécification) :

1. `main` reste la v1.2.1 stable et intacte ; aucun push direct.
2. La branche `V2` porte tout le développement.
3. La v1.2.1 est archivée dans `legacy/v1.2.1/` sur `V2`, en lecture seule.
4. Le projet Rust occupe la racine de `V2`.
5. Une PR `V2` → `main` est ouverte en fin de phase validée (ou au plus tard en fin de projet si l'utilisateur préfère poursuivre sur `V2`).

## 8. Fichiers inspectés

Documentation et configuration :

- `docs/SPEC-V2.md`
- `docs/ADR-000-stack.md`, `docs/ADR-001-strategie-depot.md`
- `docs/ARCHITECTURE.md`, `docs/roadmap.md`
- `README.md`, `legacy/README.md`
- `legacy/v1.2.1/README.md`, `legacy/v1.2.1/AGENTS.md`
- `legacy/v1.2.1/docs/V1.2_CONTRAT.md`, `legacy/v1.2.1/docs/CONTRATS.md`
- `legacy/v1.2.1/docs/INSTALLATION.md`
- `legacy/v1.2.1/requirements.txt`, `legacy/v1.2.1/requirements-asr.txt`
- `Cargo.toml`, `rust-toolchain.toml`, `rustfmt.toml`
- `.github/workflows/ci.yml`, `.gitignore`, `.gitattributes`

Code et tests :

- `legacy/v1.2.1/app/engine.py`, `server.py`, `state.py`, `beats.py`, `library.py`
- `legacy/v1.2.1/app/queue_rules.py`, `ytdl.py`, `prep.py`, `output_alsa.py`, `output_sd.py`
- `legacy/v1.2.1/app/static/index.html`, `legacy/v1.2.1/app/static/app.js`
- `legacy/v1.2.1/tests/test_output.py` (et inventaire des 8 fichiers de tests)
- `src/lib.rs`, `src/main.rs`, `tests/smoke.rs`

Commandes de vérification utilisées : `git log`, `git show`, `git rev-parse`, `git ls-tree`, `git ls-files`, `git status`, `git grep`, recherches ciblées dans les fichiers Python et JavaScript.

## 9. Limites de l'audit

- Aucun test pytest n'a été exécuté : les 138 cas sont ceux annoncés par la documentation de la v1.2.1.
- Aucun device audio, aucune carte son et aucun contrôleur n'ont été testés.
- Les réglages GitHub (protection de branche, secrets, règles de fusion) ne sont pas visibles depuis le dépôt local.
- L'audit porte sur le commit `341929b` ; les fichiers non commités de la Phase 0 (`Cargo.toml`, `src/`, `tests/`, `.github/`, `.gitignore`) sont vérifiés séparément par `docs/manual-tests.md`.

## 10. Risques et points à surveiller

| Risque | Impact | Parade |
| --- | --- | --- |
| Absence de CI et de `.gitignore` dans le commit v1.2.1 | checks non reproductibles ; risque de commiter `target/` ou des données locales | fichiers ajoutés en Phase 0 et vérifiés avant chaque push |
| Dépendances Python non épinglées | build non reproductible, rupture possible de `yt-dlp` ou FastAPI | archive figée ; V2 épingle ses dépendances via `Cargo.lock` |
| `ffmpeg`/`ffprobe` externes et architecture à pipes | latence, consommation CPU, dépendance système | remplacer par un moteur natif en Phase 1 |
| Tests sans device audio réel | régressions matérielles invisibles en CI | scénarios manuels audio en Phase 1, tests avec backend factice |
| Backends audio séparés ALSA / sounddevice | comportements divergents selon l'OS | backend `cpal` unique en V2, tests 3 OS |
| État JSON normalisé mais sans numéro de version ni migrations | dérive de format, migration manuelle | SQLite avec `user_version` en Phase 3 |
| Archive dupliquée dans `V2` | poids du dépôt, confusion de maintenance | archive en lecture seule, aucun correctif hors demande explicite |
| `yt-dlp` et CGU YouTube | cassure à chaque changement de YouTube, risque juridique | sous-processus sandboxé, avertissement CGU, aucun contournement DRM |
| UI web non GPU | impossible de tenir 60 FPS avec waveforms riches | UI `egui`/`wgpu` en Phase 1 |
| Protection de branche `main` | force-push ou push direct non vérifiable depuis le dépôt local | configurer la protection GitHub avant la PR finale |
| Secrets | aucun secret évident détecté dans l'arbre suivi lors de l'audit, mais le contrôle reste manuel | contrôle `git diff` avant chaque push, `.env` ignoré |
