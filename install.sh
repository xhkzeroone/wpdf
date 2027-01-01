#!/bin/sh
# Install wpdf for the current user only (nothing outside $HOME):
#   ~/.local/bin/wpdf, its .desktop file and icon.
# It offers itself for PDF documents ("Open with") but does not make itself the default app.
# Usage: ./install.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here"
cargo build --release
bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$bin" "$data/applications" "$data/icons/hicolor/scalable/apps" "$data/icons/hicolor/16x16/apps"
install -m 755 target/release/wpdf "$bin/wpdf"
# absolute Exec path: works even when ~/.local/bin is not in the PATH of Plasma
sed -e "s|^Exec=wpdf|Exec=$bin/wpdf|" -e "s|^X-W11-Tile=wpdf|X-W11-Tile=$bin/wpdf|" "$here/assets/wpdf.desktop" > "$data/applications/wpdf.desktop"
chmod 644 "$data/applications/wpdf.desktop"
install -m 644 "$here/assets/wpdf.svg" "$data/icons/hicolor/scalable/apps/wpdf.svg"
# the 16 px drawing of the same icon (flat glyph, for the panel and small lists)
install -m 644 "$here/assets/wpdf-16.svg" "$data/icons/hicolor/16x16/apps/wpdf.svg"
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$data/icons/hicolor" 2>/dev/null || true
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
# refresh KDE's app cache so the launcher sees it at once
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
echo "Installed: $bin/wpdf"
