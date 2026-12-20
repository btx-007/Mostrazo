#!/usr/bin/env bash
# Installs Mostrazo for the current user into ~/.local. ./install.sh --uninstall removes it again
# (the settings in ~/.config/mostrazo stay).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bin="$HOME/.local/bin/mostrazo"
app="$HOME/.local/share/applications/mostrazo.desktop"
icon="$HOME/.local/share/icons/hicolor/256x256/apps/mostrazo.png"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$bin" "$app" "$icon"
  echo "Mostrazo removed."
  exit 0
fi
install -D -m 755 "$here/mostrazo" "$bin"
install -D -m 644 "$here/mostrazo.png" "$icon"
mkdir -p "$(dirname "$app")"
sed "s|^Exec=mostrazo |Exec=\"$bin\" |" "$here/mostrazo.desktop" > "$app"
command -v update-desktop-database >/dev/null && update-desktop-database "$(dirname "$app")" || true
echo "Mostrazo installed: $bin"
