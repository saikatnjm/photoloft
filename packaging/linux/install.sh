#!/bin/sh
# Installs Photoloft for you alone (no sudo): the app, its icon and a menu entry.
set -e
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin"; share="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$bin" "$share/applications"
install -m 755 "$here/photoloft" "$bin/photoloft"
for s in 16 24 32 48 64 128 256 512; do
  d="$share/icons/hicolor/${s}x${s}/apps"; mkdir -p "$d"
  install -m 644 "$here/icons/icon-$s.png" "$d/photoloft.png"
done
sed "s|^Exec=photoloft|Exec=$bin/photoloft|" "$here/photoloft.desktop" > "$share/applications/photoloft.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$share/applications" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$share/icons/hicolor" 2>/dev/null || true
echo "Photoloft is installed. Open it from your app menu, or run: photoloft"
