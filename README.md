# Photoloft

[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/photoloft/)

**Your photos, at home on your computer.**

A love letter to **Picasa**, the photo organizer Google retired in 2016. Photoloft brings back what
people loved about it: one fast library of everything on your computer, one-click fixes, and
nothing uploaded anywhere. It's also a private Google Photos alternative: no cloud, no account,
one small native app for Windows, macOS and Linux.

**Built in Rust.** Native and drawn with [egui](https://github.com/emilk/egui): no Electron, no
WebView. About a 13 MB download, opens in under a second, and uses about 110 MB of memory.

It even reads the `.picasa.ini` files Picasa left in your folders, so years of stars, rotations,
crops and fixes come back.

> Photoloft is an independent open-source project, not affiliated with or endorsed by Google.
> Picasa is a trademark of Google LLC.

## What it does today (v0.1)

- **Your folders, as they are.** Point it at a folder (or drop one on the window). Photoloft
  finds every photo in it and its subfolders, without moving or copying anything.
- **One fast grid.** Every photo in a single scrolling view, grouped by folder, newest first.
  Thumbnails are made in the background, newest on screen first, and cached.
- **Stars and search.** Star your favourites (`S`), show only starred photos, search names and folders.
- **Viewer.** Double-click or `Enter` to open, `←` `→` to move, `Esc` to go back.
- **Basic fixes, never destructive.** Rotate, crop, *I'm Feeling Lucky* (auto contrast and
  colour), fill light, black & white and sepia. Edits live in Photoloft's library; your original
  file is never written to. *Export a copy* saves the edited photo to `Pictures/Photoloft Exports`.
- **Brings back your old library.** Reads `.picasa.ini` stars, rotations, crops and fixes the
  first time it sees a photo.

Formats: JPEG, PNG, WebP, GIF, BMP, TIFF.

## Download

One line. Linux and macOS:

```bash
curl -fsSL https://photoloft.pages.dev/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://photoloft.pages.dev/install.ps1 | iex
```

Set `PHOTOLOFT_VERSION` (for example `v0.1.0`) to install one release. Full steps, checksums and
uninstall: [photoloft.pages.dev/install.html](https://photoloft.pages.dev/install.html).

Or get the files from [Releases](https://github.com/saikatnjm/photoloft/releases/latest):

- **Windows:** `photoloft-windows-x86_64.zip`. Unzip and run `photoloft.exe`. Windows may warn that it doesn't know the app: choose *More info* → *Run anyway*.
- **macOS:** `photoloft-macos-universal.zip` (Apple Silicon and Intel). Unzip, move *Photoloft* to Applications, then right-click it → *Open* the first time (the app isn't notarized yet).
- **Linux:** `photoloft-linux-x86_64.tar.gz`. Unpack and run `./install.sh` (no sudo; `./uninstall.sh` removes it and never touches your photos).

## Build

```bash
cargo build --release
```

The binary is `target/release/photoloft`. Linux needs the usual X11/Wayland libraries; Windows
and macOS need nothing extra (SQLite is built in).

Photoloft keeps its index in your app-data folder (`~/.local/share/photoloft` on Linux) and its
thumbnails in your cache folder. Set `PHOTOLOFT_HOME=/some/dir` to keep both there instead.

## Roadmap

See [ROADMAP.md](ROADMAP.md). In short: a fast core first, then backup to any drive or server, a full editor, people and places,
RAW for photographers, smart search, and optional sync to your own devices. Every feature has to
keep the app small and quick.

## License

MIT. Made by [Saikat Roy](https://saikatroy.netlify.app/) ·
[Buy me a coffee](https://buymeacoffee.com/njmsaikat)
