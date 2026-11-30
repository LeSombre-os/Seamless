# INSTALLATION — Seamless v1.2.1 (Linux + Windows)

Guide complet : prérequis, installation automatique, vérification, dépannage,
installation manuelle et désinstallation. Pour le fonctionnement et les raccourcis,
voir le [README](../README.md).

Toutes les commandes se lancent **depuis le dossier du projet** (celui qui contient
`lancer.sh` / `lancer.ps1`). L'UI s'ouvre ensuite sur <http://127.0.0.1:8092/>.

## 1. En bref

| | Linux | Windows |
| --- | --- | --- |
| 1. Prérequis | Python 3.10+ et ffmpeg (section 2) | Python 3.10+ et ffmpeg (section 2) |
| 2. Lancer | `chmod +x *.sh` puis `./lancer.sh` | `.\lancer.ps1` |
| 3. Vérifier | `./lancer.sh --doctor` | `.\lancer.ps1 -Doctor` |

`lancer.sh` / `lancer.ps1` **installent tout seuls** les dépendances Python au premier
lancement (création de `.venv`, `pip install`), puis démarrent le serveur. Aucun
copier-coller n'est nécessaire pour un cas standard. Les dépendances système
(ffmpeg, ALSA) restent à la charge de l'OS : le lanceur affiche la commande exacte
si elles manquent.

Installation forcée ou options avancées : remplacer le lanceur par `./setup.sh` /
`.\setup.ps1` (section 3).

## 2. Prérequis

### 2.1 Logiciels

| Dépendance | Rôle | Linux | Windows |
| --- | --- | --- | --- |
| Python **3.10+** (3.12 recommandé) | serveur, moteur, UI | paquet `python3` + `python3-venv` | installateur python.org ou `winget` |
| `ffmpeg` **et** `ffprobe` | décodage audio, métadonnées, `atempo` | paquet `ffmpeg` | `winget install Gyan.FFmpeg` |
| ALSA (`libasound.so.2`) | sortie audio native Linux | `libasound2` (`libasound2t64` ≥ Ubuntu 24.04) | — |
| sounddevice / PortAudio | sortie audio Windows | — | installé automatiquement par `requirements.txt` (wheel avec PortAudio) |
| `curl` | contrôle de démarrage de `lancer.sh` | paquet `curl` | intégré à Windows 10/11 |

macOS (support secondaire) : `brew install python ffmpeg` ; le backend audio passe par
`sounddevice` (CoreAudio), installé par `requirements.txt`.

### 2.2 Commandes d'installation système

**Debian / Ubuntu / Zorin OS**

```sh
sudo apt update
sudo apt install -y python3 python3-venv ffmpeg libasound2t64
# Ubuntu 22.04 / Zorin 16-17 : remplacer libasound2t64 par libasound2
```

**Fedora** (ffmpeg via RPM Fusion) : `sudo dnf install python3 python3-pip ffmpeg alsa-lib`
**Arch** : `sudo pacman -S python ffmpeg alsa-lib`

**Windows (PowerShell)**

```powershell
winget install Python.Python.3.12
winget install Gyan.FFmpeg
```

Fermer puis rouvrir le terminal après l'installation (mise à jour du `PATH`).
Vérifier : `py -3 --version`, `ffmpeg -version`, `ffprobe -version`.

### 2.3 Espace disque

Compter environ 300 Mo pour le venv standard (numpy, FastAPI, uvicorn, yt-dlp) et
environ 200 Mo de plus avec `--with-asr` (faster-whisper). Vérifier l'espace libre :

```sh
df -h .                       # Linux
```

```powershell
Get-PSDrive C                # Windows
```

## 3. Installation automatique et options

### 3.1 Laisser le lanceur installer

```sh
./lancer.sh                  # Linux : installe si besoin, démarre, ouvre l'UI
```

```powershell
.\lancer.ps1                 # Windows : idem
```

Si PowerShell refuse d'exécuter le script (politique d'exécution) :

```powershell
powershell -ExecutionPolicy Bypass -File .\lancer.ps1
```

Au premier lancement, le script crée `.venv`, installe `requirements.txt`, contrôle
Python/ffmpeg/ALSA, puis relance le démarrage. En cas d'échec, il affiche la cause
probable, la commande exacte à exécuter et un **code retour non nul**.

### 3.2 Forcer l'installation (setup)

```sh
./setup.sh                   # Linux
./setup.sh --doctor          # contrôle seul, sans installer
```

```powershell
.\setup.ps1                  # Windows
.\setup.ps1 -Doctor          # contrôle seul
```

### 3.3 Options

| `setup.sh` | `setup.ps1` | Effet |
| --- | --- | --- |
| `--with-asr` | `-WithAsr` | installe aussi `requirements-asr.txt` (faster-whisper, ~200 Mo). **Optionnel** : jamais requis pour la lecture DJ ni pour le beat sync. |
| `--system` | `-System` | installe les paquets système manquants (ffmpeg, ALSA) via `sudo`/gestionnaire. Demande les droits admin ; jamais de pip en root. |
| `--doctor` | `-Doctor` | vérifie Python, venv, imports, `ffmpeg`/`ffprobe`, ALSA (`libasound.so.2`) et affiche OK/FAIL. Code retour 1 si un élément indispensable manque. |
| `--repair` | `-Repair` | répare l'environnement : recrée `.venv` s'il est inutilisable, réinstalle les dépendances. Ne touche ni `data/` ni `downloads/`. |
| `--quiet` | `-Quiet` | sortie console minimale ; les erreurs et le journal restent disponibles. |

Les options se combinent : `./setup.sh --repair --with-asr`, `.\setup.ps1 -Repair -WithAsr`.

Sous Linux, `./lancer.sh --doctor` et `.\lancer.ps1 -Doctor` délèguent au même
contrôle (pratique pour vérifier une installation sans installer).

### 3.4 Ce que fait le setup

1. Vérifie Python ≥ 3.10 (code retour **2** sinon).
2. Crée `.venv` dans le dossier du projet (code **3** si `venv`/`ensurepip` manque).
3. Installe `requirements.txt` dans le venv (code **4** si pip échoue).
4. Signale `ffmpeg`/`ffprobe` et ALSA manquants avec la commande adaptée (code **5**
   si une dépendance système indispensable manque et que `--system` n'a pas pu la régler).
5. Contrôle les imports (`fastapi`, `numpy`, `uvicorn`, `yt_dlp`, `sounddevice` hors
   Linux) et les binaires (code **6** si le contrôle final échoue).

Rien n'est installé hors du dossier du projet, sauf les paquets système demandés
explicitement avec `--system`. Aucun paquet Python n'est installé en root.

### 3.5 Journal et codes retour

- Journal détaillé : `data/install.log` (ajout à la suite à chaque exécution).
- Console : étapes concises ; en cas d'échec pip, les ~20 dernières lignes du journal
  et les causes probables (réseau, proxy, TLS, permissions, espace disque) sont
  affichées avec la commande manuelle exacte.

| Code | Signification |
| --- | --- |
| 0 | succès |
| 2 | Python absent ou < 3.10 |
| 3 | création/utilisation du venv impossible |
| 4 | `pip install` en échec |
| 5 | dépendance système manquante (ffmpeg, ALSA, PortAudio) |
| 6 | vérification post-installation en échec (import ou binaire) |

## 4. Vérification après installation

```sh
./lancer.sh --doctor          # Linux
```

```powershell
.\lancer.ps1 -Doctor          # Windows
```

Le rapport liste chaque élément en OK/FAIL :

```
Python 3.12 ........ OK
venv ................ OK
fastapi numpy uvicorn yt_dlp ... OK
sounddevice (Windows/macOS) ... OK
ffmpeg / ffprobe .... OK
libasound.so.2 ...... OK
```

Un FAIL sur un cœur (Python, venv, imports, ffmpeg, ALSA) donne un code retour 1 :
corriger avec la section 6, puis relancer le contrôle. Un simple avertissement
(tests absents, ASR non installé) ne bloque pas le démarrage.

Ensuite, `./lancer.sh` / `.\lancer.ps1` démarre le serveur et ouvre
<http://127.0.0.1:8092/>. Arrêt : `./stop.sh`, `.\stop.ps1` ou bouton **Tout couper**.

## 5. Installation manuelle (si les scripts échouent)

À utiliser quand l'installation automatique est bloquée (politique d'entreprise,
proxy exotique, script modifié). Les commandes reprennent exactement ce que fait
`setup`.

### 5.1 Linux

```sh
cd /chemin/vers/Seamless
python3 -m venv .venv
.venv/bin/python -m pip install --upgrade pip
.venv/bin/python -m pip install -r requirements.txt
ffmpeg -version && ffprobe -version
ldconfig -p | grep libasound.so.2       # ALSA présente ?
.venv/bin/python -c "import fastapi, numpy, uvicorn, yt_dlp; print('imports OK')"
.venv/bin/python -m app.server --port 8092
```

Vérification rapide dans un autre terminal : `curl -sf http://127.0.0.1:8092/api/state`.
Pour le lancement en arrière-plan et l'ouverture de l'UI, utiliser `./lancer.sh`.

Avec un autre interpréteur : `SEAMLESS_PY=/usr/bin/python3.12 ./lancer.sh`.

### 5.2 Windows (PowerShell)

```powershell
cd C:\chemin\vers\Seamless
py -3 -m venv .venv
.\.venv\Scripts\python.exe -m pip install --upgrade pip
.\.venv\Scripts\python.exe -m pip install -r requirements.txt
ffmpeg -version
ffprobe -version
.\.venv\Scripts\python.exe -c "import fastapi, numpy, uvicorn, yt_dlp, sounddevice; print('imports OK')"
.\.venv\Scripts\python.exe -m app.server --port 8092
```

Si `py` est absent mais `python` disponible : remplacer `py -3` par `python`.
Si les scripts sont bloqués : `Unblock-File .\setup.ps1, .\lancer.ps1` puis
`powershell -ExecutionPolicy Bypass -File .\setup.ps1`.

### 5.3 Option ASR (facultative)

```sh
.venv/bin/python -m pip install -r requirements-asr.txt
```

```powershell
.\.venv\Scripts\python.exe -m pip install -r requirements-asr.txt
```

`faster-whisper` n'est **pas** nécessaire pour lire, mixer, synchroniser les beats ou
utiliser l'UI : la lecture DJ fonctionne sans ASR.

## 6. Dépannage

### 6.1 Python absent ou trop vieux (code 2)

Symptôme : `Python introuvable`, `Python 3.10+ requis (trouvé : 3.8)`.

```sh
python3 --version
sudo apt install python3 python3-venv          # Debian/Ubuntu/Zorin
```

```powershell
py -3 --version
winget install Python.Python.3.12
```

Après une mise à jour, ouvrir un nouveau terminal. Un `.venv` créé avec l'ancien
Python doit être recréé : `./setup.sh --repair` ou `.\setup.ps1 -Repair`
(ou supprimer `.venv` puis relancer).

### 6.2 `python3-venv` manquant (code 3)

Symptôme : `ensurepip is not available`, `No module named venv`, `création du venv
impossible`.

```sh
sudo apt install python3-venv
# si le venv cible un Python précis :
sudo apt install python3.12-venv
```

Windows : réinstaller Python en cochant **Add python.exe to PATH** et l'option
`pip`/`venv` de l'installateur python.org, ou `winget install Python.Python.3.12`.

### 6.3 pip : réseau, proxy, TLS, certificats (code 4)

Symptôme : `Could not find a version`, `Connection timed out`, `SSL:
CERTIFICATE_VERIFY_FAILED`, `ProxyError`.

1. Vérifier le réseau : `curl -I https://pypi.org/simple/` (Windows :
   `Invoke-WebRequest https://pypi.org/simple/ -UseBasicParsing`).
2. Proxy d'entreprise : définir `HTTPS_PROXY` / `HTTP_PROXY` (et `NO_PROXY` pour
   `127.0.0.1`, `localhost`) avant de relancer, ou passer `--proxy` à pip.
3. TLS / certificat interne : installer le certificat de l'entreprise dans le magasin
   système, ou indiquer le bundle à pip :
   `.venv/bin/python -m pip install --cert /chemin/ca.pem -r requirements.txt`.
   Windows : `.\.venv\Scripts\python.exe -m pip install --cert C:\chemin\ca.pem -r requirements.txt`.
4. Horloge système déréglée : une date fausse casse TLS. Corriger l'heure puis relancer.
5. Miroir interne : `--index-url https://miroir.exemple/simple`.
6. `--trusted-host` ne contourne TLS que ponctuellement, sur un miroir maîtrisé :
   à éviter comme solution permanente.

Toujours relancer avec le Python du venv (`.venv/bin/python -m pip`, jamais `pip`
global ni `sudo pip`).

### 6.4 Permissions (ne jamais utiliser pip en root)

Symptôme : `Permission denied`, `[Errno 13]`, `Read-only file system`.

- Le projet et `.venv` doivent appartenir à l'utilisateur qui lance Seamless.
  Si un setup a été lancé avec `sudo` par erreur :
  `sudo chown -R "$USER":"$USER" .venv data downloads`.
- Ne **jamais** faire `sudo pip install` : les paquets Python restent dans `.venv`,
  jamais dans le système.
- Sous Windows, éviter d'installer le projet dans `C:\Program Files` ou un dossier
  synchronisé OneDrive : préférer `C:\Users\<vous>\Seamless`. Ne pas lancer en
  administrateur.
- Dossier en lecture seule (clé USB, partage réseau) : copier le projet dans le
  dossier personnel.

### 6.5 Espace disque

Symptôme : `No space left on device`, `Errno 28`, pip qui s'arrête brutalement.

```sh
df -h .        # Linux : libérer de l'espace
du -sh .venv data downloads
```

```powershell
Get-PSDrive C
Get-ChildItem .venv, data, downloads | Measure-Object -Property Length -Sum
```

Supprimer les anciens journaux (`data/server.log*`) si nécessaire ; ne pas supprimer
le dossier musique. Compter ~300 Mo pour le venv et ~200 Mo de plus avec l'ASR.

### 6.6 ffmpeg / ffprobe absents (code 5)

Symptôme : `ffmpeg introuvable`, erreur au premier morceau.

```sh
sudo apt install ffmpeg          # Debian/Ubuntu/Zorin
ffmpeg -version && ffprobe -version
```

```powershell
winget install Gyan.FFmpeg
ffmpeg -version
ffprobe -version
```

Ouvrir un nouveau terminal après l'installation. Si `winget` n'est pas disponible :
télécharger une build ffmpeg, extraire, ajouter le dossier `bin` au `PATH`.
Utiliser la même session (terminal) pour installer et lancer Seamless.

### 6.7 ALSA / `libasound.so.2` absente (Linux, code 5)

Symptôme : `OSError: libasound.so.2: cannot open shared object file` au démarrage.

```sh
sudo apt install libasound2t64     # Ubuntu 24.04+ / Zorin récent
sudo apt install libasound2        # Ubuntu 22.04 / Debian 12
ldconfig -p | grep libasound.so.2
```

Sans carte son (serveur headless, conteneur), l'import ALSA échoue : c'est un
environnement non prévu pour la lecture réelle. Le repli `sounddevice` exige
`libportaudio2` : `sudo apt install libportaudio2`, puis
`.venv/bin/python -m pip install sounddevice`.

### 6.8 PortAudio / sounddevice (Windows)

Symptôme : `sounddevice requis`, `PortAudio library not found`, aucun device.

```powershell
.\.venv\Scripts\python.exe -m pip install --force-reinstall sounddevice
.\.venv\Scripts\python.exe -c "import sounddevice; print(sounddevice.query_devices())"
```

Vérifier dans **Paramètres → Système → Son** qu'une sortie est active et définie par
défaut. Un casque Bluetooth déconnecté peut laisser un device fantôme : rebasculer sur
les haut-parleurs. Le wheel Windows de `sounddevice` embarque PortAudio ; ne pas
installer PortAudio séparément.

### 6.9 Port 8092 déjà occupé

```sh
ss -ltnp | grep 8092            # ou : lsof -i :8092
./stop.sh                       # arrête l'instance Seamless connue
./lancer.sh 8093                # autre port
```

```powershell
Get-NetTCPConnection -LocalPort 8092
netstat -ano | findstr :8092
.\stop.ps1
.\lancer.ps1 -Port 8093
```

Une instance déjà lancée garde son port : les lanceurs le détectent et ouvrent l'URL
réelle. Arrêter l'ancienne avant d'en démarrer une autre sur un port différent.

### 6.10 Antivirus, SmartScreen, ExecutionPolicy

- **ExecutionPolicy** : `powershell -ExecutionPolicy Bypass -File .\setup.ps1`
  (portée du processus uniquement). Pour la session courante :
  `Set-ExecutionPolicy -Scope Process Bypass`.
- **Fichiers bloqués après téléchargement ZIP** :
  `Unblock-File .\setup.ps1, .\lancer.ps1, .\lancer.vbs, .\installer.ps1`.
- **SmartScreen** : « Informations complémentaires » → « Exécuter quand même » sur un
  script téléchargé depuis une source de confiance.
- **Antivirus** : ajouter une exclusion pour le dossier du projet (ou au minimum
  `.venv\` et le dossier ffmpeg) si l'installation est lente ou si des fichiers
  disparaissent du venv. Ne jamais désactiver l'antivirus globalement.

### 6.11 Chemins avec espaces, accents ou caractères spéciaux

- Toujours entourer les chemins de guillemets :
  `cd "/home/moi/Ma musique/Seamless"`, `cd "D:\Ma musique\Seamless"`.
- PowerShell : préférer `-LiteralPath` pour les cmdlets et `& ".\lancer.ps1"` si le
  chemin du script contient des espaces.
- Éviter `!`, `%`, `^` et `&` dans le nom des dossiers si un script `cmd.exe`/`.vbs`
  est utilisé ; les accents sont acceptés en UTF-8 (scripts `.ps1` enregistrés avec BOM).
- Ne pas déplacer le projet après création de `.venv` : les chemins internes du venv
  sont absolus. En cas de déplacement : supprimer `.venv` et relancer le setup.

### 6.12 L'installation silencieuse échoue

`--quiet` / `-Quiet` ne masque pas la cause : relancer sans l'option pour voir les
étapes, puis consulter `data/install.log` (dernières lignes = l'erreur réelle).
Tester ensuite `--doctor` / `-Doctor`, puis `--repair` / `-Repair`. Si le venv est
corrompu (interruption, disque plein), le supprimer et relancer :

```sh
rm -rf .venv && ./setup.sh
```

```powershell
Remove-Item -Recurse -Force .venv
.\setup.ps1
```

### 6.13 L'UI ne s'ouvre pas

Le serveur peut être lancé sans navigateur : ouvrir manuellement
<http://127.0.0.1:8092/>. Si la page ne répond pas, consulter `data/server.log`
(Windows : aussi `data\server.err.log`). Vérifier qu'aucun pare-feu local ne bloque
`127.0.0.1`. Le port réel est celui affiché par le lanceur.

## 7. Désinstallation

1. **Arrêter le serveur** : `./stop.sh` (Linux), `.\stop.ps1` (Windows), ou bouton
   **Tout couper** dans l'UI.
2. **Supprimer les raccourcis** (uniquement si `installer.sh` / `installer.ps1` a été
   utilisé) :

   ```sh
   rm -f ~/.local/share/applications/seamless.desktop \
         ~/Bureau/seamless.desktop ~/Desktop/seamless.desktop
   update-desktop-database ~/.local/share/applications 2>/dev/null
   ```

   ```powershell
   Remove-Item "$([Environment]::GetFolderPath('Desktop'))\Seamless.lnk" -ErrorAction SilentlyContinue
   Remove-Item "$([Environment]::GetFolderPath('Programs'))\Seamless.lnk" -ErrorAction SilentlyContinue
   ```

3. **Supprimer les données runtime et l'environnement Python** :

   ```sh
   rm -rf .venv data downloads
   ```

   ```powershell
   Remove-Item -Recurse -Force .venv, data, downloads
   ```

   | Élément | Contenu | Conséquence |
   | --- | --- | --- |
   | `.venv/` | paquets Python | recréé au prochain setup |
   | `data/` | état, file, historique, cues, BPM, logs | perte de la reprise et des analyses (recalculées) |
   | `downloads/` | imports et téléchargements yt-dlp | perte de ces fichiers uniquement |

4. **Supprimer le dossier du projet** si l'application n'est plus souhaitée.

Le dossier musique personnel (`SEAMLESS_MUSIC_DIR`, `~/Music`, `./music`) n'est
**jamais** supprimé ni modifié par Seamless : il est lu en lecture seule. Les paquets
Python vivant dans `.venv`, il n'y a rien à désinstaller au niveau système (hors
ffmpeg/ALSA, communs à d'autres applications).

## 8. Voir aussi

- [README](../README.md) — fonctionnalités, raccourcis, architecture.
- [PORTABILITE.md](PORTABILITE.md) — backends audio, matrice Linux/Windows/macOS, limites.
- [CONTRATS.md](CONTRATS.md) — API, moteur, beat sync et pré-analyse (v1.2.1).
