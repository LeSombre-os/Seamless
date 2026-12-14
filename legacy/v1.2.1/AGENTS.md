# AGENTS.md — Seamless

DJ de soirée autonome, local-first. Cahier des charges : `cahier_des_charges_seamless.md` (règle d'or : zéro silence).

## Environnement

- venv dédié : `~/.venvs/autodj` (Python 3.12) — installé, stable
- Lancement : `./lancer.sh` (port **8092** ; 8090 = ajean, 8005 = EdittingHub — ne pas toucher) ; installe les dépendances au premier lancement. Options `--with-asr`, `--system`, `--doctor`, `--repair`, `--quiet` (`-WithAsr`… sous Windows), guide `docs/INSTALLATION.md`.
- Déps : numpy, fastapi, uvicorn, yt-dlp, pytest/httpx (tests), sounddevice (Windows/macOS uniquement, marqueur de plateforme). Linux : backend ALSA natif via ctypes (`app/output_alsa.py`). `faster-whisper` (~200 Mo) est **optionnel** (`--with-asr`), jamais requis en lecture.

## Règles

- Dossier musique local (configurable via `SEAMLESS_MUSIC_DIR` / `--music-dir`) : lecture seule, ne jamais écrire dedans. Les **dossiers virtuels** (`app/library.py`, `data/library.json`) ne déplacent aucun fichier — simple classement en base.
- Downloads yt-dlp → `downloads/` du projet. État → `data/` (state.json, cues.json, beats.json, library.json). Écritures atomiques (tmp + rename).
- Stable : toute erreur de décodage/lecture → skip + événement, jamais de crash. Toute I/O longue → thread/queue, jamais le thread serveur.
- Qualité audio : stéréo float32, samplerate du device, gains croisés selon la courbe réglée (linéaire / égal-puissance / douce / coupe), rampes de gain (~100 ms) — jamais de discontinuité brutale (clics).
- Tests : `pytest tests/` — **138 tests** headless (injectés sans device audio réel ; 136 hors Linux, les 2 cas ALSA étant désélectionnés par `-k "not alsa"`). Un test = assert, pas de framework lourd.
- Style : code minimum, commentaires utiles. Pas de dépendances lourdes (librosa interdit — Version 2 seulement).
- Ne jamais modifier `PROJETS.md`, `.learnings/` ou la racine workspace depuis ce projet.
- Windows/OSX : code portable (chemins via pathlib, subprocess via sys.executable quand possible) — le portage réel est un suivi.

## Layout

```
app/
  __init__.py
  output_alsa.py   # backend lecture ALSA natif (Linux, ctypes)
  output_sd.py     # backend lecture sounddevice (Windows/macOS)
  engine.py        # moteur mixage/crossfade/cues + atempo beat sync (S1)
  beats.py         # BPM / grille : enveloppe RMS 100 Hz (numpy, sans librosa), cache RAM + data/beats.json, plan_sync
  prep.py          # pré-analyse de fond : 4 prochaines pistes + courante, thread daemon
  library.py       # dossiers virtuels (data/library.json) — aucun fichier déplacé
  state.py         # persistance session (S3)
  queue_rules.py   # file auto : anti-doublon, espacement artiste, historique
  ytdl.py          # téléchargement (S2)
  server.py        # FastAPI + SSE + static (S5) : /api/library, /api/state, /api/settings
  static/          # index.html, app.js, style.css (S4)
tests/             # engine, state, queue_rules, ytdl, api, beats, library, prep (138 tests)
downloads/, data/, docs/ (CONTRATS.md = contrat d'intégration — le respecter à la lettre)
```

## API (v1.2 / v1.2.1)

- `POST /api/library` : `create_folder`, `rename_folder`, `delete_folder`, `assign`, `folder_autofill`, `track_autofill`.
- `/api/state` enrichi : `folders`, `auto_eligible`, lignes banque `folder/folder_name/autofill/eligible`, lignes file `bpm/sync`, `playing.sync`.
- `/api/settings` accepte `beat_sync` et `auto_queue.mode`.
- `POST /api/import?folder=<id>` : range les imports dans le dossier courant (400 si inconnu).
- `POST /api/bank/clear` : `{scope:"downloads"}` ou `{scope:"folder", folder:<id>}` ; réponse `{removed, kept, folder}`.
