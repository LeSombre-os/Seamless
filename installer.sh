#!/bin/sh
# Seamless — installe un raccourci de bureau et une entrée de menu (Linux).
# Usage : ./installer.sh
# Crée ~/.local/share/applications/seamless.desktop (+ copie sur le Bureau s'il existe).
# Si les dépendances manquent, setup.sh est lancé automatiquement avant.
# Codes retour : 0 raccourcis créés (même si le setup a échoué, message affiché)
#               1 écriture du raccourci impossible
cd "$(dirname "$0")" || exit 1
ABS=$(pwd)

APP_DIR="$HOME/.local/share/applications"
DESKTOP_FILE="$APP_DIR/seamless.desktop"

chmod +x setup.sh lancer.sh stop.sh installer.sh 2>/dev/null

# même règle que lancer.sh : SEAMLESS_PY > .venv > venvs locaux > python3
runtime_ok() {
  command -v "$1" >/dev/null 2>&1 || return 1
  "$1" -c 'import fastapi, numpy, uvicorn, yt_dlp' >/dev/null 2>&1 || return 1
  case "$(uname -s 2>/dev/null)" in
    Linux) return 0 ;;
    *) "$1" -c 'import sounddevice' >/dev/null 2>&1 ;;
  esac
}
USABLE=""
for c in "${SEAMLESS_PY:-}" ".venv/bin/python" "$HOME/.venvs/seamless/bin/python" \
         "$HOME/.venvs/autodj/bin/python" python3; do
  [ -n "$c" ] || continue
  runtime_ok "$c" && { USABLE=1; break; }
done
if [ -z "$USABLE" ]; then
  echo "dépendances manquantes — installation automatique avant de créer les raccourcis…"
  sh "$ABS/setup.sh" --quiet
  RC=$?
  if [ "$RC" -ne 0 ]; then
    echo ""
    echo "installation incomplète (code $RC) — les raccourcis sont créés quand même."
    echo "corrigez avec : \"$ABS/setup.sh\"   (diagnostic : \"$ABS/setup.sh\" --doctor)"
    echo "journal : \"$ABS/data/install.log\""
  fi
fi

# guillemets seulement si le chemin contient une espace (Exec n'est pas un shell)
q() { case "$1" in *" "*) printf '"%s"' "$1" ;; *) printf '%s' "$1" ;; esac; }

mkdir -p "$APP_DIR" || { echo "impossible de créer $APP_DIR"; exit 1; }
cat > "$DESKTOP_FILE" <<EOF
[Desktop Entry]
Type=Application
Name=Seamless
Comment=DJ de soirée autonome
Exec=$(q "$ABS/lancer.sh")
Path=$ABS
Icon=$ABS/app/static/icon.png
Terminal=false
Categories=AudioVideo;Audio;Player;
StartupNotify=false
EOF
chmod +x "$DESKTOP_FILE"
echo "entrée de menu : $DESKTOP_FILE"

# copie sur le Bureau (premier dossier existant)
for d in "$HOME/Bureau" "$HOME/Desktop"; do
  if [ -d "$d" ]; then
    cp "$DESKTOP_FILE" "$d/seamless.desktop" && chmod +x "$d/seamless.desktop" \
      && echo "raccourci bureau : $d/seamless.desktop"
    # GNOME : marquer comme fiable (sinon « lanceur non approuvé »)
    command -v gio >/dev/null 2>&1 && \
      gio set "$d/seamless.desktop" metadata::trusted true 2>/dev/null
    break
  fi
done

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" 2>/dev/null
fi

echo "terminé — Seamless est dans le menu applications ; désinstallation : rm \"$DESKTOP_FILE\""
exit 0
