#!/bin/sh
# Photoloft installer for Linux and macOS. No root needed.
#
#   curl -fsSL https://photoloft.pages.dev/install.sh | sh
#
# Downloads a release from GitHub, checks its SHA-256 against the release's SHA256SUMS.txt, then:
#   Linux: ~/.local/bin/photoloft, plus an app menu entry and icon
#   macOS: ~/Applications/Photoloft.app
# Run it again to update.
# One version:  curl -fsSL https://photoloft.pages.dev/install.sh | PHOTOLOFT_VERSION=v0.1.0 sh
# Remove:       curl -fsSL https://photoloft.pages.dev/install.sh | sh -s -- --uninstall
set -eu

REPO="saikatnjm/photoloft"

say() { printf '> %s\n' "$*"; }
die() { printf 'x %s\n' "$*" >&2; exit 1; }

get() {
  if command -v curl >/dev/null 2>&1; then curl -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then wget -qO "$2" "$1"
  else die "Needs curl or wget."; fi
}

# Everything runs from main, so a half-downloaded script does nothing.
main() {
  OS=$(uname -s)
  case "$OS" in
    Linux)
      case "$(uname -m)" in
        x86_64|amd64) ASSET=photoloft-linux-x86_64.tar.gz ;;
        *) die "No ready-made Photoloft for Linux on $(uname -m) yet. Build it from source: https://github.com/$REPO#build" ;;
      esac ;;
    Darwin) ASSET=photoloft-macos-universal.zip ;;
    *) die "This script is for Linux and macOS. On Windows, in PowerShell: irm https://photoloft.pages.dev/install.ps1 | iex" ;;
  esac
  share="${XDG_DATA_HOME:-$HOME/.local/share}"

  if [ "${1:-}" = "--uninstall" ]; then
    if [ "$OS" = Darwin ]; then
      rm -rf "$HOME/Applications/Photoloft.app"
    else
      rm -f "$HOME/.local/bin/photoloft" "$share/applications/photoloft.desktop"
      for s in 16 24 32 48 64 128 256 512; do rm -f "$share/icons/hicolor/${s}x${s}/apps/photoloft.png"; done
    fi
    say "Photoloft is removed. Your photos and library were not touched."
    return 0
  fi

  if [ -n "${PHOTOLOFT_VERSION:-}" ]; then
    URL="https://github.com/$REPO/releases/download/v${PHOTOLOFT_VERSION#v}"
  else
    URL="https://github.com/$REPO/releases/latest/download"
  fi

  TMP=$(mktemp -d)
  trap 'rm -rf "$TMP"' EXIT
  trap 'exit 1' INT TERM

  say "Downloading $ASSET"
  get "$URL/$ASSET" "$TMP/$ASSET" || die "Download failed. All releases: https://github.com/$REPO/releases"
  get "$URL/SHA256SUMS.txt" "$TMP/SHA256SUMS.txt" || die "Couldn't download SHA256SUMS.txt to check the file. Nothing was installed."
  want=$(awk -v f="$ASSET" '$2 == f || $2 == "*" f { print $1 }' "$TMP/SHA256SUMS.txt")
  if command -v sha256sum >/dev/null 2>&1; then have=$(sha256sum "$TMP/$ASSET" | cut -d' ' -f1)
  else have=$(shasum -a 256 "$TMP/$ASSET" | cut -d' ' -f1); fi
  [ -n "$want" ] && [ "$want" = "$have" ] || die "Checksum mismatch: the download is damaged or was changed. Nothing was installed."
  say "Checksum OK"

  if [ "$OS" = Darwin ]; then
    ditto -x -k "$TMP/$ASSET" "$TMP/x" || die "The download couldn't be unpacked."
    app="$TMP/x/photoloft-macos-universal/Photoloft.app"
    [ -d "$app" ] || die "The download has no Photoloft.app inside."
    dest="$HOME/Applications"
    mkdir -p "$dest"
    rm -rf "$dest/Photoloft.app.new"
    cp -R "$app" "$dest/Photoloft.app.new"
    rm -rf "$dest/Photoloft.app"
    mv "$dest/Photoloft.app.new" "$dest/Photoloft.app"
    say "Installed $dest/Photoloft.app. Open it from Spotlight, or run: open ~/Applications/Photoloft.app"
  else
    tar -xzf "$TMP/$ASSET" -C "$TMP" || die "The download couldn't be unpacked."
    # The archive's own installer puts the program, icons and menu entry in place.
    sh "$TMP/photoloft-linux-x86_64/install.sh"
    case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) say "To run it from a terminal, add ~/.local/bin to your PATH." ;; esac
  fi
}

main "$@"
