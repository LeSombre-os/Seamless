#!/bin/sh
# ============================================================================
# Seamless — installation / réparation de l'environnement Python (Linux, macOS).
#
#   ./setup.sh              .venv + dépendances Python, vérifie ffmpeg/ALSA
#   ./setup.sh --with-asr   ajoute faster-whisper (~200 Mo, optionnel : Seamless
#                           n'utilise PAS l'ASR en lecture)
#   ./setup.sh --system     installe aussi les paquets système manquants
#                           (sudo apt/dnf/pacman/zypper, brew sur macOS)
#   ./setup.sh --doctor     rapport OK/FAIL, ne modifie rien ; exit 1 si un
#                           élément indispensable manque
#   ./setup.sh --repair     supprime puis recrée .venv
#   ./setup.sh --quiet      silencieux sauf erreurs (utilisé par lancer.sh)
#
# Codes retour : 0 ok · 2 Python absent/trop ancien (ou option invalide) · 3 venv
#               4 pip · 5 dépendance système (ffmpeg/ffprobe, ALSA, PortAudio)
#               6 vérification post-install
# Journal : data/install.log (ajouté, jamais réécrit).
# ============================================================================
set -u

WITH_ASR=0
SYSTEM=0
DOCTOR=0
REPAIR=0
QUIET=0

usage() {
  cat <<'EOF'
Usage : ./setup.sh [--with-asr] [--system] [--doctor] [--repair] [--quiet]
  --with-asr  installe aussi faster-whisper (~200 Mo, ASR non utilisé en lecture)
  --system    installe les paquets système manquants (sudo/brew)
  --doctor    rapport OK/FAIL sans rien modifier (exit 1 si un coeur manque)
  --repair    supprime puis recrée .venv
  --quiet     silencieux sauf erreurs
Codes retour : 0 ok · 2 Python · 3 venv · 4 pip · 5 système · 6 post-check
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --with-asr) WITH_ASR=1 ;;
    --system)   SYSTEM=1 ;;
    --doctor)   DOCTOR=1 ;;
    --repair)   REPAIR=1 ;;
    --quiet|-q) QUIET=1 ;;
    -h|--help)  usage; exit 0 ;;
    *) printf 'option inconnue : %s\n\n' "$1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

cd "$(dirname "$0")" || { printf 'dossier du script inaccessible\n' >&2; exit 1; }
ROOT=$(pwd)
VENV="$ROOT/.venv"
PYBIN="$VENV/bin/python"
LOG="$ROOT/data/install.log"
REQ="$ROOT/requirements.txt"
[ "$WITH_ASR" -eq 1 ] && REQ="$ROOT/requirements-asr.txt"
OS=$(uname -s 2>/dev/null || printf unknown)

# ---------------------------------------------------------------------------
# messages / journal
# ---------------------------------------------------------------------------
say()  { [ "$QUIET" -eq 1 ] || printf '%s\n' "$*"; }
warn() { printf '%s\n' "$*" >&2; }

log() {
  [ "$DOCTOR" -eq 1 ] && return 0
  [ -d "$ROOT/data" ] || mkdir -p "$ROOT/data" 2>/dev/null || return 0
  printf '[%s] %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*" >>"$LOG" 2>/dev/null || true
}

TMP="${TMPDIR:-/tmp}/seamless-install.$$"
: >"$TMP" 2>/dev/null || TMP="/dev/null"
trap 'rm -f "$TMP"' 0 1 2 15

# ---------------------------------------------------------------------------
# gestionnaires de paquets + commandes exactes affichées à l'utilisateur
# ---------------------------------------------------------------------------
PM=""
case "$OS" in
  Linux)
    if command -v apt-get >/dev/null 2>&1; then PM=apt-get
    elif command -v dnf >/dev/null 2>&1; then PM=dnf
    elif command -v pacman >/dev/null 2>&1; then PM=pacman
    elif command -v zypper >/dev/null 2>&1; then PM=zypper
    fi ;;
  Darwin)
    command -v brew >/dev/null 2>&1 && PM=brew ;;
esac

cmd_python() {
  case "$PM" in
    apt-get) printf 'sudo apt install python3 python3-venv' ;;
    dnf)     printf 'sudo dnf install python3 python3-pip' ;;
    pacman)  printf 'sudo pacman -S python' ;;
    zypper)  printf 'sudo zypper install python3 python3-pip' ;;
    brew)    printf 'brew install python@3.12' ;;
    *)       printf 'installez Python 3.10+ depuis https://www.python.org/downloads/' ;;
  esac
}

cmd_venv() {
  case "$PM" in
    apt-get) printf 'sudo apt install python3-venv' ;;
    dnf)     printf 'sudo dnf install python3-pip' ;;
    pacman)  printf 'sudo pacman -S python python-pip' ;;
    zypper)  printf 'sudo zypper install python3-pip' ;;
    brew)    printf 'brew install python@3.12' ;;
    *)       printf 'installez le module venv/ensurepip de votre Python' ;;
  esac
}

cmd_ffmpeg() {
  case "$PM" in
    apt-get) printf 'sudo apt install ffmpeg' ;;
    dnf)     printf 'sudo dnf install ffmpeg   # dépôt RPM Fusion requis' ;;
    pacman)  printf 'sudo pacman -S ffmpeg' ;;
    zypper)  printf 'sudo zypper install ffmpeg' ;;
    brew)    printf 'brew install ffmpeg' ;;
    *)       printf 'installez ffmpeg et ffprobe puis vérifiez : ffmpeg -version' ;;
  esac
}

cmd_alsa() {
  case "$PM" in
    apt-get) printf 'sudo apt install libasound2   # Ubuntu 24.04+ : sudo apt install libasound2t64' ;;
    dnf)     printf 'sudo dnf install alsa-lib' ;;
    pacman)  printf 'sudo pacman -S alsa-lib' ;;
    zypper)  printf 'sudo zypper install alsa-lib' ;;
    *)       printf 'installez ALSA (libasound2) pour votre distribution' ;;
  esac
}

venv_pkg() {
  case "$PM" in
    apt-get) printf 'python3-venv' ;;
    dnf|zypper) printf 'python3-pip' ;;
    pacman) printf 'python' ;;
    brew) printf 'python@3.12' ;;
    *) printf '' ;;
  esac
}

ffmpeg_pkg() {
  case "$PM" in
    apt-get|dnf|pacman|zypper|brew) printf 'ffmpeg' ;;
    *) printf '' ;;
  esac
}

alsa_pkg() {
  case "$PM" in
    apt-get) printf 'libasound2' ;;
    dnf|pacman|zypper) printf 'alsa-lib' ;;
    *) printf '' ;;
  esac
}

# sudo uniquement pour les paquets système, jamais pour pip
system_install() {
  [ -n "$PM" ] || return 1
  [ -n "${1:-}" ] || return 1
  log "paquets système ($PM) : $*"
  case "$PM" in
    apt-get) as_root apt-get install -y "$@" ;;
    dnf)     as_root dnf install -y "$@" ;;
    pacman)  as_root pacman -S --needed --noconfirm "$@" ;;
    zypper)  as_root zypper --non-interactive install "$@" ;;
    brew)    brew install "$@" ;;
    *) return 1 ;;
  esac
}

as_root() {
  if [ "$(id -u)" -eq 0 ]; then "$@"
  elif [ "$PM" = brew ]; then "$@"
  elif command -v sudo >/dev/null 2>&1; then sudo "$@"
  else return 127
  fi
}

# ---------------------------------------------------------------------------
# sondes
# ---------------------------------------------------------------------------
python_ok() {
  [ -n "${1:-}" ] && command -v "$1" >/dev/null 2>&1 && \
    "$1" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 10) else 1)' >/dev/null 2>&1
}
python_version() { "$1" -c 'import sys; print("%d.%d.%d" % sys.version_info[:3])' 2>/dev/null; }

find_python() {
  for c in "${SEAMLESS_PY:-}" python3.13 python3.12 python3.11 python3.10 python3 python; do
    [ -n "$c" ] || continue
    if python_ok "$c"; then printf '%s' "$c"; return 0; fi
  done
  return 1
}

venv_ok() {
  [ -x "$PYBIN" ] && [ -f "$VENV/pyvenv.cfg" ] && \
    "$PYBIN" -c 'import sys' >/dev/null 2>&1
}

rm_venv() {
  # garde-fou : ne supprimer que <projet>/.venv
  case "$VENV" in
    */.venv) [ -n "$ROOT" ] && rm -rf "$VENV" ;;
    *) return 1 ;;
  esac
}

imports_ok() {
  command -v "$1" >/dev/null 2>&1 || return 1
  "$1" -c 'import fastapi, numpy, uvicorn, yt_dlp' >/dev/null 2>&1 || return 1
  if [ "$OS" != Linux ]; then
    "$1" -c 'import sounddevice' >/dev/null 2>&1 || return 1
  fi
  return 0
}

find_runtime() {
  for c in "${SEAMLESS_PY:-}" "$PYBIN" "$HOME/.venvs/seamless/bin/python" \
           "$HOME/.venvs/autodj/bin/python" python3 python; do
    [ -n "$c" ] || continue
    if imports_ok "$c"; then printf '%s' "$c"; return 0; fi
  done
  return 1
}

alsa_ok() {
  [ "$OS" = Linux ] || return 0
  "$1" -c 'import ctypes, ctypes.util
p = ctypes.util.find_library("asound") or "libasound.so.2"
ctypes.CDLL(p)' >/dev/null 2>&1
}

alsa_path() {
  "$1" -c 'import ctypes.util; print(ctypes.util.find_library("asound") or "libasound.so.2")' 2>/dev/null \
    || printf 'introuvable'
}

# ---------------------------------------------------------------------------
# --doctor : ne modifie rien
# ---------------------------------------------------------------------------
doctor_run() {
  FAIL=0
  PMTXT=""
  [ -n "$PM" ] && PMTXT=" ($PM)"
  printf 'Seamless — diagnostic (aucune modification)\n'
  printf 'OS       : %s%s\n' "$OS" "$PMTXT"

  SYSPY=$(find_python) || SYSPY=""
  if [ -n "$SYSPY" ]; then
    printf '[OK]   Python   %s (%s)\n' "$(python_version "$SYSPY")" "$SYSPY"
  else
    printf '[FAIL] Python   3.10+ introuvable — %s\n' "$(cmd_python)"
    FAIL=$((FAIL + 1))
  fi
  if [ -n "${SEAMLESS_PY:-}" ] && ! python_ok "$SEAMLESS_PY"; then
    printf '[WARN] SEAMLESS_PY=%s inutilisable (%s)\n' "$SEAMLESS_PY" \
      "$(python_version "$SEAMLESS_PY" 2>/dev/null || printf introuvable)"
  fi

  RT=$(find_runtime) || RT=""
  if [ -n "$RT" ]; then
    printf '[OK]   imports  fastapi numpy uvicorn yt_dlp (%s)\n' "$RT"
  else
    printf '[FAIL] imports  fastapi/numpy/uvicorn/yt_dlp absents — ./setup.sh\n'
    FAIL=$((FAIL + 1))
  fi

  VENVTXT=""
  if venv_ok; then
    VENVTXT=".venv"
  elif [ -x "$HOME/.venvs/seamless/bin/python" ]; then
    VENVTXT="$HOME/.venvs/seamless (hors projet)"
  elif [ -x "$HOME/.venvs/autodj/bin/python" ]; then
    VENVTXT="$HOME/.venvs/autodj (repli hors projet)"
  fi
  if [ -n "$VENVTXT" ]; then
    printf '[OK]   venv     %s\n' "$VENVTXT"
  elif [ -n "$RT" ]; then
    printf '[WARN] venv     absent — ./setup.sh crée .venv (interpréteur utilisé : %s)\n' "$RT"
  else
    printf '[FAIL] venv     absent — ./setup.sh\n'
    FAIL=$((FAIL + 1))
  fi

  if [ "$OS" != Linux ]; then
    if [ -n "$RT" ] && "$RT" -c 'import sounddevice' >/dev/null 2>&1; then
      printf '[OK]   sounddevice\n'
    else
      printf '[FAIL] sounddevice absent — brew install portaudio (macOS) puis ./setup.sh\n'
      FAIL=$((FAIL + 1))
    fi
  fi

  for b in ffmpeg ffprobe; do
    if command -v "$b" >/dev/null 2>&1; then
      printf '[OK]   %-8s %s\n' "$b" "$("$b" -version 2>/dev/null | sed -n '1p')"
    else
      printf '[FAIL] %-8s absent — %s\n' "$b" "$(cmd_ffmpeg)"
      FAIL=$((FAIL + 1))
    fi
  done

  if [ "$OS" = Linux ]; then
    ALSA_PY="$RT"
    [ -n "$ALSA_PY" ] || ALSA_PY="$SYSPY"
    if [ -n "$ALSA_PY" ] && alsa_ok "$ALSA_PY"; then
      printf '[OK]   ALSA     libasound (%s)\n' "$(alsa_path "$ALSA_PY")"
    else
      printf '[FAIL] ALSA     libasound.so.2 introuvable — %s\n' "$(cmd_alsa)"
      FAIL=$((FAIL + 1))
    fi
  fi

  if [ "$FAIL" -eq 0 ]; then
    printf '\nTout est en place — lancez : ./lancer.sh\n'
    return 0
  fi
  printf '\n%d problème(s) — corrigez puis relancez ./setup.sh\n' "$FAIL"
  return 1
}

if [ "$DOCTOR" -eq 1 ]; then
  doctor_run
  exit $?
fi

# ---------------------------------------------------------------------------
# installation
# ---------------------------------------------------------------------------
say "Seamless — installation"
log "=== setup.sh (with_asr=$WITH_ASR system=$SYSTEM repair=$REPAIR) ==="
log "os=$OS pm=${PM:-aucun} root=$ROOT"

if [ "$(id -u)" -eq 0 ] && [ "$OS" != Darwin ]; then
  warn "note : exécution en root — .venv appartiendra à root ; préférez un utilisateur normal"
  log "avertissement : exécution root"
fi

PY=$(find_python) || PY=""
if [ -z "$PY" ]; then
  warn "Python 3.10+ introuvable."
  if [ -n "${SEAMLESS_PY:-}" ]; then
    if command -v "$SEAMLESS_PY" >/dev/null 2>&1; then
      warn "  SEAMLESS_PY=$SEAMLESS_PY → $(python_version "$SEAMLESS_PY") (3.10+ requis)"
    else
      warn "  SEAMLESS_PY=$SEAMLESS_PY : introuvable"
    fi
  fi
  warn "  installation : $(cmd_python)"
  warn "  puis relancez : ./setup.sh"
  log "échec : Python 3.10+ introuvable"
  exit 2
fi
say "Python : $(python_version "$PY") ($PY)"
log "python=$PY version=$(python_version "$PY")"

# venv : -repair force la recréation ; un venv cassé est réparé automatiquement
if [ "$REPAIR" -eq 1 ] && [ -d "$VENV" ]; then
  say "réparation : suppression de .venv…"
  log "repair : suppression .venv"
  rm_venv || { warn "suppression de $VENV impossible"; exit 3; }
fi
if [ -d "$VENV" ] && ! venv_ok; then
  say ".venv incomplet/cassé — recréation…"
  log "venv cassé : recréation"
  rm_venv || { warn "suppression de $VENV impossible"; exit 3; }
fi

if ! venv_ok; then
  say "création de .venv…"
  log "venv : $PY -m venv $VENV"
  if ! "$PY" -m venv "$VENV" >>"$LOG" 2>&1; then
    VPKG=$(venv_pkg)
    if [ "$SYSTEM" -eq 1 ] && [ -n "$VPKG" ]; then
      say "module venv absent — installation système : $VPKG"
      system_install "$VPKG" >>"$LOG" 2>&1 || true
    fi
    if ! venv_ok; then
      warn "création du venv impossible — cause probable : module venv/ensurepip absent,"
      warn "permissions ou espace disque insuffisant."
      warn "  commande : $(cmd_venv)"
      warn "  puis     : ./setup.sh"
      warn "  journal  : data/install.log"
      [ -s "$LOG" ] && tail -n 10 "$LOG" >&2
      log "échec : création venv"
      exit 3
    fi
  fi
fi

if ! "$PYBIN" -m pip --version >>"$LOG" 2>&1; then
  say "pip absent du venv — ensurepip…"
  log "pip absent : ensurepip"
  "$PYBIN" -m ensurepip --upgrade >>"$LOG" 2>&1 || true
fi
if ! "$PYBIN" -m pip --version >>"$LOG" 2>&1; then
  warn "pip indisponible dans .venv — cause probable : ensurepip absent de cette installation Python."
  warn "  commande : \"$PYBIN\" -m ensurepip --upgrade"
  warn "  puis     : ./setup.sh --repair"
  log "échec : pip absent"
  exit 3
fi

if [ ! -f "$REQ" ]; then
  warn "$REQ introuvable — projet incomplet (le fichier requirements est requis)."
  log "échec : $REQ introuvable"
  exit 4
fi

pip_failed() {
  warn ""
  warn "pip install a échoué (code $PIP_RC). Causes probables :"
  if grep -Eqi 'SSL|certificate|CERTIFICATE_VERIFY_FAILED' "$TMP" 2>/dev/null; then
    warn "  • TLS/certificats — proxy d'entreprise ou antivirus HTTPS :"
    warn "    export HTTPS_PROXY=http://proxy:port  (ou ajoutez --trusted-host pypi.org --trusted-host files.pythonhosted.org)"
  fi
  if grep -Eqi 'ProxyError|proxy|407' "$TMP" 2>/dev/null; then
    warn "  • proxy : définissez HTTPS_PROXY / HTTP_PROXY (et éventuellement NO_PROXY)"
  fi
  if grep -Eqi 'Permission denied|Errno 13|read-only' "$TMP" 2>/dev/null; then
    warn "  • permissions : le dossier du projet doit être accessible en écriture"
  fi
  if grep -Eqi 'No space left|disk full' "$TMP" 2>/dev/null; then
    warn "  • espace disque insuffisant — libérez de la place (df -h .)"
  fi
  if grep -Eqi 'name resolution|NewConnectionError|ConnectTimeout|Read timed out|getaddrinfo|Network is unreachable' "$TMP" 2>/dev/null; then
    warn "  • réseau/DNS : vérifiez la connexion (pare-feu, VPN, proxy)"
  fi
  if grep -Eqi 'Could not find a version|No matching distribution' "$TMP" 2>/dev/null; then
    warn "  • aucune version compatible avec ce Python — Python 3.12 est recommandé"
  fi
  warn "  • réseau/proxy/TLS, permissions du dossier, espace disque"
  warn ""
  warn "20 dernières lignes ($LOG) :"
  tail -n 20 "$TMP" >&2
  warn ""
  warn "commande manuelle exacte :"
  warn "  \"$PYBIN\" -m pip install --retries 5 --timeout 60 -r \"$1\""
  warn "puis relancez : ./lancer.sh   (diagnostic : ./setup.sh --doctor)"
  log "échec pip (code $PIP_RC)"
  exit 4
}

if [ "$WITH_ASR" -eq 1 ]; then
  say "option --with-asr : faster-whisper en plus (ASR non utilisé par Seamless en lecture, ~200 Mo)"
fi
say "dépendances Python ($(basename "$REQ")) — installation (peut prendre 1-2 min)…"
log "pip install --retries 5 --timeout 60 -r $REQ"
"$PYBIN" -m pip install --retries 5 --timeout 60 --disable-pip-version-check -r "$REQ" >"$TMP" 2>&1
PIP_RC=$?
cat "$TMP" >>"$LOG" 2>/dev/null || true
[ "$PIP_RC" -ne 0 ] && pip_failed "$REQ"

SUCCESS_LINE=$(grep '^Successfully installed' "$TMP" 2>/dev/null | tail -n 1)
if [ -n "$SUCCESS_LINE" ]; then say "$SUCCESS_LINE"; else say "dépendances Python : déjà à jour"; fi

MISSING_MODS=$("$PYBIN" -c 'import importlib.util as u
print(" ".join(m for m in ("fastapi", "numpy", "uvicorn", "yt_dlp") if u.find_spec(m) is None))' 2>/dev/null) \
  || MISSING_MODS="fastapi numpy uvicorn yt_dlp (import impossible)"
if [ -n "$MISSING_MODS" ]; then
  warn "vérification post-install : module(s) introuvable(s) : $MISSING_MODS"
  warn "  commande : \"$PYBIN\" -m pip install -r \"$REQ\""
  log "échec post-check imports : $MISSING_MODS"
  exit 6
fi

if [ "$OS" != Linux ] && ! "$PYBIN" -c 'import sounddevice' >>"$LOG" 2>&1; then
  warn "sounddevice ne s'importe pas — cause probable : PortAudio absent ou wheel endommagée."
  warn "  macOS   : brew install portaudio puis \"$PYBIN\" -m pip install --force-reinstall sounddevice"
  warn "  Windows : \"$PYBIN\" -m pip install --force-reinstall sounddevice"
  log "échec import sounddevice"
  exit 5
fi

MISSING=""
for b in ffmpeg ffprobe; do
  command -v "$b" >/dev/null 2>&1 || MISSING="$MISSING $b"
done
ALSA_BAD=0
[ "$OS" = Linux ] && ! alsa_ok "$PYBIN" && ALSA_BAD=1

if [ -n "$MISSING" ] || [ "$ALSA_BAD" -eq 1 ]; then
  if [ "$SYSTEM" -eq 1 ]; then
    FPKG=$(ffmpeg_pkg)
    if [ -n "$MISSING" ] && [ -n "$FPKG" ]; then
      say "paquet(s) système manquant(s):$MISSING — installation…"
      system_install "$FPKG" >>"$LOG" 2>&1 || warn "installation système impossible — $(cmd_ffmpeg)"
    fi
    APKG=$(alsa_pkg)
    if [ "$ALSA_BAD" -eq 1 ] && [ -n "$APKG" ]; then
      say "ALSA manquant — installation…"
      if ! system_install "$APKG" >>"$LOG" 2>&1 && [ "$PM" = apt-get ]; then
        system_install libasound2t64 >>"$LOG" 2>&1 || warn "installation ALSA impossible — $(cmd_alsa)"
      fi
    fi
    MISSING=""
    for b in ffmpeg ffprobe; do
      command -v "$b" >/dev/null 2>&1 || MISSING="$MISSING $b"
    done
    ALSA_BAD=0
    [ "$OS" = Linux ] && ! alsa_ok "$PYBIN" && ALSA_BAD=1
  fi
  if [ -n "$MISSING" ] || [ "$ALSA_BAD" -eq 1 ]; then
    [ -n "$MISSING" ] && warn "binaire(s) manquant(s):$MISSING"
    warn "  commande : $(cmd_ffmpeg)"
    if [ "$ALSA_BAD" -eq 1 ]; then
      warn "ALSA : libasound.so.2 introuvable"
      warn "  commande : $(cmd_alsa)"
    fi
    warn "  (ou : ./setup.sh --system pour installer automatiquement)"
    log "échec système : missing=$MISSING alsa=$ALSA_BAD"
    exit 5
  fi
fi

log "=== ok (with_asr=$WITH_ASR) ==="
say ""
if [ "$WITH_ASR" -eq 1 ]; then
  say "ok — ASR installé (optionnel ; non utilisé par Seamless en lecture) — lancez ./lancer.sh"
else
  say "ok — lancez ./lancer.sh"
fi
exit 0
