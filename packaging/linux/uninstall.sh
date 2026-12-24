#!/bin/sh
# Removes the app and its menu entry. Your photos and your library (stars, edits) are left alone.
share="${XDG_DATA_HOME:-$HOME/.local/share}"
rm -f "$HOME/.local/bin/photoloft" "$share/applications/photoloft.desktop"
for s in 16 24 32 48 64 128 256 512; do rm -f "$share/icons/hicolor/${s}x${s}/apps/photoloft.png"; done
echo "Photoloft is removed. Your photos were not touched."
