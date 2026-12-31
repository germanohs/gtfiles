#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
default_bin="$PROJECT_DIR/target/release/GTFiles"
if [[ -f "$PROJECT_DIR/GTFiles" ]]; then
  default_bin="$PROJECT_DIR/GTFiles"
fi
BIN_PATH="${1:-$default_bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"

# A mesma codificação que desktop_entry usa no aplicativo. O Exec recebe
# um único argumento de programa e conserva o campo %U para as pastas.
if [[ ! -f "$BIN_PATH" || ! -x "$BIN_PATH" || "$BIN_PATH" == *$'\n'* || "$BIN_PATH" == *$'\r'* ]]; then
  echo "Executável inválido: $BIN_PATH" >&2
  exit 1
fi
[[ "$BIN_PATH" = /* ]] || BIN_PATH="$PWD/$BIN_PATH"
exec_path="$BIN_PATH"
if [[ ! "$BIN_PATH" =~ ^[a-zA-Z0-9/._+-]+$ ]]; then
  exec_path=${BIN_PATH//\\/\\\\}
  exec_path=${exec_path//\"/\\\"}
  exec_path=${exec_path//\$/\\\$}
  exec_path=${exec_path//\`/\\\`}
  exec_path=${exec_path//%/%%}
  exec_path="\"${exec_path//\\/\\\\}\""
fi

# O GIO valida o executável antes de expandir %%.
if [[ "$BIN_PATH" == *%* ]]; then
  exec_path="/usr/bin/env -- $exec_path"
fi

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

launcher="$DATA_HOME/applications/br.gt.Files.desktop"
temp=$(mktemp "$launcher.XXXXXXXX")
trap 'unlink "$temp"' EXIT
while IFS= read -r line; do
  printf '%s\n' "${line/#Exec=GTFiles /Exec="$exec_path" }"
done < "$SCRIPT_DIR/br.gt.Files.desktop" > "$temp"
chmod 644 "$temp"
mv -fT "$temp" "$launcher"
trap - EXIT

command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$DATA_HOME/icons/hicolor" || true
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DATA_HOME/applications" || true
command -v kbuildsycoca6 >/dev/null 2>&1 && kbuildsycoca6 --noincremental >/dev/null 2>&1 || true

echo "Ícone e atalho desktop do GT Files instalados em $DATA_HOME."
