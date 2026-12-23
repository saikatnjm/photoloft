# Photoloft roadmap

The goal: everything a desktop photo organizer would have in 2026 if it had never been shut down,
for everyone from casual users to artists and photographers, and still super lightweight.

**House rules for every stage**

- One native Rust binary, no WebView. Size and memory are measured every release; a feature that
  makes the app heavy is trimmed, put behind an option, or not shipped.
- Local first. Nothing leaves the computer unless you turn on a sync you host yourself.
- Originals are never changed. Edits are recipes; exports are new files.
- Heavy work (scanning, thumbnails, faces, AI) runs in the background at low priority and never
  makes the window wait.

## Stage 1: the fast core (v0.1, done)

Folder library (SQLite), background scanning, cached thumbnail grid grouped by folder, stars,
search, viewer, basic fixes (rotate, crop, auto fix, fill light, B&W, sepia), export a copy,
`.picasa.ini` import.

## Stage 2: back up anywhere (v0.2)

Losing photos is the one thing nobody forgives, so backup comes before everything else. The UI
has to be obvious to someone who has never heard the word "sync":

- **One screen, three steps:** *Where to?* → *What?* (everything, or some folders) → *Back up now*.
  A big status line says "Your 12,408 photos are backed up · last time today 09:12".
- **Destinations people already have:** an external drive or USB stick, a network folder / NAS
  (SMB), your own server (SFTP), cloud storage you choose (S3-compatible: Backblaze B2,
  Cloudflare R2, Wasabi, MinIO; WebDAV: Nextcloud, ownCloud). Several destinations at once.
- **Automatic:** daily or weekly, or "when this drive is plugged in". Runs at low priority and
  pauses on battery.
- **Safe by design:** copies only what changed; never deletes from the backup unless you ask;
  checks every file after copying; keeps your edits and stars with the photos; optional
  encryption with a password you keep.
- **Restore** a single photo, a folder, or everything, to the original place or a new one.
- Built in plain Rust, each destination a small optional part, so the app stays light.

## Stage 3: everyday comfort (v0.3)

- Watch folders live (new photos appear without a rescan).
- Timeline view (by year and month) next to the folder view.
- Albums that don't move files; tags and captions; ratings and colour labels.
- Multi-select: star, tag, export, move to album, copy to a folder, many at once.
- Real EXIF panel (camera, lens, exposure); slideshow; full-screen; zoom to 100% and pan.
- Duplicate and near-duplicate finder.
- Videos: thumbnails and playback through the system's player.
- Light theme; native file dialogs; app icons and installers for all three systems.

## Stage 4: a real editor (v0.4–0.5)

- Tuning: exposure, contrast, highlights, shadows, temperature, tint, saturation, vibrance.
- Straighten, crop with aspect ratios, red-eye, retouch (spot heal).
- Effects: sharpen, soft focus, glow, vignette, film grain, tints; saveable presets.
- Curves and levels with a live histogram; before / after; edit history with undo per step.
- Copy and paste edits across photos; batch edit and batch export (size, format, watermark).
- GPU shaders for live previews.

## Stage 5: people and places (v0.6)

- Face detection and grouping on the device (small ONNX models, downloaded only if you turn it on).
- Name people; "People" albums; import old face names from `.picasa.ini`.
- Map of photos with GPS; add places by hand; trips grouped by place and date.

## Stage 6: for photographers and artists (v0.7–0.8)

- RAW support (via a pure-Rust decoder) with a non-destructive develop panel.
- XMP sidecars (read and write) to work alongside Lightroom, darktable and digiKam.
- Colour management (ICC profiles), soft proofing; 16-bit pipeline.
- Artist tools: reference boards, colour palette extraction, PSD/KRA/CLIP previews, collections.
- Collages, contact sheets, posters and prints.

## Stage 7: smart, still private (v0.9)

- Search by what is in the photo ("beach", "dog", "receipt") with an on-device image model.
- Text in photos (OCR), "memories" of this day in past years, auto-made highlight albums.
- Blur detection and "pick the best of a burst".

## Stage 8: your own Google Photos (v1.0)

- Optional sync between your own computers and phones over your network, or through a small
  self-hosted server. No account with us; no lock-in.
- Share an album as a link from your own server; import from Google Takeout.
- Companion mobile app for backup from the phone.
