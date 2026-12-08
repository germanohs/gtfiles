#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
BIN_PATH="${1:-$PROJECT_DIR/target/release/GTFiles}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"

mkdir -p \
  "$DATA_HOME/icons/hicolor/scalable/apps" \
  "$DATA_HOME/icons/hicolor/32x32/apps" \
  "$DATA_HOME/icons/hicolor/48x48/apps" \
  "$DATA_HOME/icons/hicolor/64x64/apps" \
  "$DATA_HOME/icons/hicolor/128x128/apps" \
  "$DATA_HOME/icons/hicolor/256x256/apps" \
  "$DATA_HOME/icons/hicolor/512x512/apps" \
  "$DATA_HOME/applications"

cp "$SCRIPT_DIR/icons/br.gt.Files.svg" "$DATA_HOME/icons/hicolor/scalable/apps/br.gt.Files.svg"
for sz in 32 48 64 128 256 512; do
  cp "$SCRIPT_DIR/icons/br.gt.Files-${sz}.png" "$DATA_HOME/icons/hicolor/${sz}x${sz}/apps/br.gt.Files.png"
done

sed "s|^Exec=.*|Exec=\"$BIN_PATH\"|" "$SCRIPT_DIR/br.gt.Files.desktop" > "$DATA_HOME/applications/br.gt.Files.desktop"

command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$DATA_HOME/icons/hicolor" || true
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DATA_HOME/applications" || true
command -v kbuildsycoca6 >/dev/null 2>&1 && kbuildsycoca6 --noincremental >/dev/null 2>&1 || true

echo "Ícone e atalho desktop do GT Files instalados em $DATA_HOME."
