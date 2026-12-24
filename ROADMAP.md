# Photoloft roadmap

The goal: everything a desktop photo organizer would have in 2026 if Picasa had never been shut
down. A private alternative to Google Photos that works for casual users, photographers and
artists, and stays super lightweight.

This is a multi-year plan. Versions are targets, not promises. Order matters more than dates:
safety first (backup), then comfort, then editing, then the heavy and optional things.

## Weight budget (the most important rule)

Photoloft must stay super lightweight. This is checked on every release, in CI, and a release
that breaks it does not ship.

| Measure | Budget |
| --- | --- |
| Download (base app) | under ~15 MB per platform |
| Start to usable window | under 1 second |
| Memory, idle, normal library | about 100 MB |
| CPU when idle | 0%: no background work, no polling, no timers that wake the app |
| 100,000-photo library | scrolling stays smooth, search under 200 ms |

- **The base app stays small forever.** It holds the library, grid, viewer, basic editor,
  backup and the MCP server. Nothing else.
- **Every heavy feature is an optional add-on**, downloaded only when the user turns it on, shown
  with its size, removable in one click, never part of the base download:
  - AI models (content search, OCR, faces, blur detection)
  - the RAW engine and camera profiles
  - maps and the offline place database
  - video codecs and the video player
  - face grouping
  - HEIC/AVIF/JXL decoders where they need large libraries
  - stitching, stacking and other big editing tools
- Add-ons load only when used and unload when done. Turning one off returns memory and disk.
- Every stage below respects this budget. A stage's "Weight" line says which parts are add-ons.
  If a feature cannot fit, it is trimmed, moved to an add-on, or dropped.

## House rules for every stage

- One native Rust binary, no WebView.
- Fast. The window never waits for scanning, thumbnails, faces or AI. Heavy work runs in the
  background at low priority and stops when idle.
- Private. Local first. Nothing leaves the computer unless the user turns on a feature that
  needs it and picks the place it goes.
- Nothing is on by default if it sends data anywhere, downloads a model, or changes files.
- Originals are never changed. Edits are recipes; exports are new files.
- Plain words. Menus and messages are written for someone who has never heard of "EXIF",
  "sync" or "codec". Technical names live in tooltips and the Info panel.
- Every stage ships with tests, docs and screenshots before release.

## Stage 1: the fast core (v0.1, done)

- Folder library in SQLite, background scanning, cached thumbnail grid grouped by folder.
- Stars, search, viewer.
- Basic non-destructive fixes: rotate, crop, auto fix, fill light, B&W, sepia.
- `.picasa.ini` import. Export a copy.

## Done since v0.1

- [x] Delete to the system Trash, with Undo (Ctrl+Z).
- [x] Slideshow with crossfade, and fullscreen.
- [x] Zoom with mouse wheel or pinch, drag to pan.
- [x] Batch export: resize, quality, rename.
- [x] Backup to a USB drive, NAS or folder (v0.2 core): incremental, never deletes, automatic
      when the drive is connected.
- [x] Duplicate finder: exact copies and similar shots.
- [x] Design pass with drawn line icons.

## Stage 2: the missing basics (v0.1.x)

Goal: make the app feel finished before anything new is added.

- Info panel: dimensions, file size, date, camera and lens, exposure, GPS.
- Right-click menu on photos, folders and the empty grid.
- Multi-select: Ctrl and Shift click, drag-select, Select all, Select none, Invert.
- Bulk star, rotate and export on the selection.
- Selection count and total size in the status bar.
- Keyboard shortcuts list (press `?`), and the same actions in menus.
- Open in file manager, copy path, open with another app.
- Weight: no new dependencies.

## Stage 3: back up anywhere (v0.2, core done)

Goal: losing photos is the one thing nobody forgives, so backup comes before everything else.
The UI has to be obvious to someone who has never heard the word "sync".

- **One screen, three steps:** *Where to?*, *What?* (everything, or some folders), *Back up
  now*. A big status line says "Your 12,408 photos are backed up. Last time: today 09:12".
- **Destinations people already have:**
  - External drive or USB stick.
  - Network folder or NAS (SMB).
  - Your own server (SFTP).
  - S3-compatible storage you choose (Backblaze B2, Cloudflare R2, Wasabi, MinIO).
  - WebDAV (Nextcloud, ownCloud).
  - Several destinations at once.
- **Automatic:** daily or weekly, or "when this drive is plugged in". Low priority, pauses on
  battery and on metered networks.
- **Safe by design:**
  - Copies only what changed.
  - Never deletes from the backup unless the user asks.
  - Checks every file after copying.
  - Keeps edits, stars and albums with the photos.
  - Optional encryption with a password the user keeps.
- **Restore:** one photo, one folder, or everything, to the original place or a new one.
- Backup health badge: "everything is safe" or "3 photos are not backed up yet".
- Weight: each network destination is a small optional part; plain Rust, no big SDKs.

## Stage 4: organizing (v0.3)

Goal: find and arrange photos without moving files around.

- **Albums** that do not move files. Manual albums and folders of albums.
- **Tags and captions.** Type-ahead, nested tags, rename and merge tags.
- **Ratings and colour labels** (stars, five colours); filter and sort by them.
- **Smart albums:** saved searches ("5 stars, tagged Family, taken in 2019").
- **Timeline and calendar view:** by year, month and day, with a scrubber on the side.
- **Move and copy** files between folders from inside the app, with a preview of what happens.
- **Batch rename:** patterns using date, counter, camera and folder; preview before applying.
- **Trash with undo (done):** deleting goes to the system trash or a Photoloft trash; restore any time.
- **Watch folders live:** new photos appear without a rescan, using system file events, not polling.
- **External drives:** photos on an unplugged drive stay visible (thumbnails kept), marked
  offline, and come back when the drive does.
- **Duplicates finder (done):** exact copies first, then near-duplicates; keep the best, trash the rest.
- **Search with filters:** `camera:canon year:2021 tag:beach stars:>=4`.
- Weight: all in the base app, built on the existing SQLite database.

## Stage 5: more file types (v0.4)

Goal: open whatever is in the folder.

- **Common formats in the base:** JPEG, PNG, WebP, GIF, BMP, TIFF (including 16-bit).
- **HEIC/HEIF** (iPhone), **AVIF**, **JPEG XL:** add-on decoders, downloaded on first need
  (the app asks once, shows the size).
- **RAW preview:** show the embedded JPEG fast for most cameras (full RAW develop is Stage 11).
- **Video:** thumbnails and playback through an optional video add-on or the system player; trim
  and save a clip later.
- **Live Photos and motion photos:** show the still, play the motion on hover or key press.
- **Burst groups** stacked as one item.
- **Sidecar awareness:** `.xmp`, `.aae`, `.picasa.ini` and JSON files are read, and kept with
  the photo when it moves.
- A clear "this file can't be opened" message with the reason, never a blank tile.
- Weight: HEIC/AVIF/JXL and video codecs are add-ons, not in the base.

## Stage 6: a better viewer (v0.5)

Goal: looking at photos should be the nicest part of the app.

- **Fullscreen (done)** with hidden controls and smooth next/previous (neighbours preloaded).
- **Zoom (done: wheel, pinch, pan)** to fit, fill, 100% and 1:1; pan by drag; zoom with wheel and pinch.
- **Slideshow (done: crossfade)** with transitions, per-slide time, shuffle, loop, and music from a folder the
  user picks.
- **Compare** 2 to 4 photos side by side with linked zoom and pan; pick the best, reject the rest.
- **Histogram** and clipping warnings.
- **Map view:** photos with GPS on a map; click a pin to open the photo.
- **Filmstrip** and quick-info overlay, each switchable.
- **Dark and light themes**, following the system by default.
- Touchpad and touchscreen gestures.
- Weight: map tiles and the map part are an add-on; everything else is in the base.

## Stage 7: a real editor (v0.6)

Goal: fix and improve photos in a few clicks, without touching the original.

- **Geometry:** crop with aspect presets (1:1, 4:5, 3:2, 16:9, passport and print sizes),
  straighten, flip, perspective correction, lens distortion.
- **Light:** exposure, contrast, highlights, shadows, whites, blacks, brightness.
- **Colour:** white balance (temperature, tint, picker), saturation, vibrance, HSL per colour,
  split toning, B&W mixer.
- **Curves and levels** with a live histogram.
- **Detail:** sharpen, noise reduction, clarity, dehaze.
- **Effects:** vignette, grain, soft focus, glow, tilt-shift, tints.
- **Retouch:** spot heal and clone, red-eye, blemish removal.
- **Text and frames:** captions on the photo, borders, rounded corners, a small built-in
  sticker set.
- **Collages:** grids and free layouts, with templates.
- **Presets:** save and share looks as small files; a starter set.
- **Copy and paste edits** across photos; **sync edits** to the whole selection.
- **Batch edits** on a selection or an album.
- **Edit history:** every step listed, undo and redo to any point, before/after toggle, reset.
- **XMP sidecar export** of basic edits so Lightroom, darktable and digiKam can read them.
- GPU preview where available, with a plain CPU fallback.
- Weight: edits are small recipes run by one pixel pipeline; no editing library bundled.
  Heavy tools (stitching, big retouch models) are add-ons.

## Stage 8: sharing and export (v0.7)

Goal: get photos out, in the right size, in a few clicks.

- **Export presets:** email, web, social, full quality, print; format, quality, size,
  sharpening, colour space, metadata to keep or remove (location stripped by default when sharing).
- **Watermark** on export: text or logo, position, opacity, saved presets.
- **Share sheet:** the system share menu on each platform.
- **Email-sized copies** attached through the default mail app.
- **Private link:** upload to storage the user owns (S3, SFTP, WebDAV) and get a link; links
  can expire; nothing goes through our servers.
- **Web gallery:** make a static website from an album (plain HTML, works without scripts),
  ready for any host, with a few clean themes.
- **Printing:** system print dialog, print sizes, borders, **contact sheets** and proofs as PDF.
- **Export history** with "do it again" for the same settings.
- Drag photos out into other apps and chat windows.
- Weight: reuses the Stage 3 storage parts; gallery themes are plain files.

## Stage 9: people and places (v0.8)

Goal: "show me Grandma" and "show me our Lisbon trip", without a cloud.

- **Faces:** detect and group on the device with a small model, downloaded only when turned on,
  running at low priority. Name people, merge and split groups, confirm or reject matches.
- **People albums**, and import of old face names from `.picasa.ini`.
- **Places:** read GPS, add or fix places by hand, drag photos onto the map to set a location.
- **Reverse geocoding offline:** a small downloadable place database turns coordinates into city
  and country names. No lookups over the internet.
- **Trips:** automatic groups by date and place, renamable.
- **Fix the clock:** shift dates for a camera or folder (wrong time zone, dead battery).
- **EXIF/IPTC editor:** dates, captions, keywords, copyright, GPS; batch edit; written to the
  file only when the user says so.
- Weight: face model and place database are add-ons, each with its size shown.

## Stage 10: smart and still private (v0.9)

Goal: modern search and clean-up, all on the device.

- **Search by content:** "beach", "dog", "receipt", "sunset" with a small image-text model.
- **Search by text in photos** (OCR), in many languages, including Bangla.
- **Objects and scenes** as automatic, editable tags.
- **Memories:** "this day in past years", trips, people, seasons; made as albums, never pushed
  as notifications.
- **Best of burst** and "pick the sharpest" suggestions.
- **Blur, closed-eyes and bad-exposure detection** to speed up clean-up.
- **Similar photos** ("more like this").
- **Auto-enhance** suggestions the user accepts or ignores.
- A visible "what is running" panel so nothing works in secret.
- Weight: every model is an optional download, off by default, listed with size and speed,
  run on CPU by default, loaded only while working, removable in one click.

## Stage 11: for photographers (v0.10)

Goal: a lightweight, honest alternative for people who shoot a lot.

- **RAW pipeline:** pure-Rust decoding for common cameras, demosaic, non-destructive develop
  panel, camera profiles, lens corrections, 16-bit working space.
- **Culling mode:** full-screen, keyboard only, fast. Pick, reject, star, colour, next. Works
  on a card straight after import.
- **Pick and reject flags**, filter by flag, "delete rejects" with confirmation.
- **Import dialog:** copy from a card or camera into dated folders, rename on import, skip
  already imported photos, add copyright and tags, verify copies, make a second copy at the same time.
- **Focus peaking** and zoom-to-check sharpness.
- **Colour management:** ICC profiles, display profile, **soft-proofing**.
- **Presets and batch develop**, sync settings, virtual copies (several looks per photo).
- **HDR merge, panorama stitching, focus stacking:** later, optional, separate add-ons.
- **Tethered shooting:** maybe, only if it stays small and works on all three systems.
- **Interop:** read and write XMP sidecars; read Lightroom and darktable ratings, labels and keywords.
- Weight: the RAW engine and camera profiles are an add-on, not in the base download.

## Stage 12: for artists (v0.11)

Goal: a calm place for images that are not just photos.

- **Palette extraction:** dominant colours of a photo or set, copy as hex, save swatches.
- **Reference boards:** free-form canvases of images and notes, saved as files, exportable.
- **High-resolution zoom:** very large images (scans, paintings, panoramas) open and pan
  smoothly using tiles.
- **Previews** for PSD, KRA, CLIP, ORA and other art formats where a flattened preview exists.
- **Colour accuracy:** ICC-aware display, a "show true colours" toggle, neutral grey background,
  no UI tint around the picture.
- **Collections** across folders with notes, sources and licence fields.
- **Grid and guide overlays** (thirds, golden ratio, custom) for composition study.
- **Compare versions** of the same work (sketch, draft, final).
- Weight: palette, boards and tiles are small base features; extra format previews are add-ons.

## Stage 13: bring your own AI (built-in MCP) (v0.12)

Off by default. When switched on, Photoloft runs a small local MCP server so the AI model of
*your* choice (Claude, ChatGPT, a local model, anything that speaks MCP) can work with your
library, using your own token. Photoloft never ships a model and never sends photos anywhere
by itself.

- **Tools the AI can call:**
  - Search, list folders, albums and tags, read photo info.
  - Star, label, tag, caption.
  - Apply edits (the same non-destructive recipes as the editor), copy and paste edits.
  - Make albums and smart albums, find duplicates.
  - Export copies, run a backup.
- **You stay in charge:**
  - Read-only by default.
  - Changes need a per-session "allow changes" switch.
  - Every change shows in an activity list, and each one can be undone.
  - Deleting is never offered as a tool; at most "move to trash", behind its own switch.
  - Photo contents reach the model only when the user allows image access, and the setting
    says so in plain words.
- **Local only:** the server listens on this computer (stdio or localhost), with a token the
  user can reset in one click.
- **Plain settings:** one screen with an on/off switch, a "copy setup for my AI app" button, a
  list of allowed tools and the activity list.
- Rate and size limits so an AI cannot slow the app down.
- Example prompts in the docs: "make a Lisbon 2019 album of my best 5-star photos".
- Weight: a small built-in server that does nothing and uses no CPU until switched on.

## Stage 14: import from everywhere (v0.13)

Goal: moving in must be easy and must never lose dates, albums or names.

- **Google Photos / Takeout:** read the zip files or folders, match the JSON sidecars, restore
  original dates, GPS, captions and albums, merge split zips, handle the known filename quirks.
- **Apple Photos library:** albums, favourites, dates and people names where possible.
- **Lightroom catalog (`.lrcat`):** keywords, ratings, flags, collections, basic edits.
- **digiKam, darktable, Picasa:** tags, ratings, albums, faces where the format allows.
- **Phone and camera import:**
  - Over USB: MTP on Windows and Linux, the system importer on macOS.
  - Over Wi-Fi: pick photos from a page opened on the phone, no app needed, local network only.
- **Dry run first:** every import shows what it will do and what it cannot read.
- Import never changes the source library.
- Weight: each importer is a small optional part, loaded only when used.

## Stage 15: your own Google Photos (v1.0)

Goal: the full experience on hardware the user owns. Version 1.0 means the base is stable,
fast, documented, within the weight budget, and available everywhere.

- **LAN sync** between computers: pair with a code, copy what changed, no account.
- **End-to-end encrypted backup and sync:** the storage provider sees only encrypted blocks.
- **Self-hosted sync server:** one small binary or container for a home server or cheap VPS.
- **Shared albums** from the user's own server: invite by link, view-only or contribute,
  optional password and expiry.
- **Companion mobile app** (Android first, then iOS): back up the phone to the user's own
  destination, browse the library, share a photo. Same rules: no account with us.
- **Conflict handling** in plain words ("two edits of this photo, keep both?").
- **Selective sync:** thumbnails only on the phone, full size on request.
- **Stability work:** library file format frozen, migrations tested, long-term support for 1.x.
- Weight: sync is an optional part; the base app does not carry server code.

## Platform and quality (runs through every stage)

### Performance and weight checks

- The Weight budget table above is enforced in CI: base download size, start time, idle memory,
  idle CPU and the 100,000-photo benchmark are measured on every release and compared with the
  last one. A regression blocks the release.
- First scan of a large library never blocks the interface; it can be paused and resumed.
- Thumbnails load on demand and are freed when off-screen.
- Add-ons are measured too: each lists its size and memory use in the app.
- A benchmark library and a repeatable benchmark run ship with the source.

### Accessibility

- Screen reader support through AccessKit; every control has a name and a role.
- Keyboard-only use for every action, visible focus, no keyboard traps.
- High-contrast theme; colour is never the only signal (colour labels also have names).
- Scalable UI (75% to 250%), respecting the system scale.
- Reduced-motion setting for slideshows and transitions.
- Alt text for photos from captions, and from on-device descriptions if the user turned them on.

### Localisation

- All text in translation files; no text built by gluing pieces together.
- Right-to-left layout support.
- Launch languages: English, Bangla, Hindi, Spanish, French, German, Portuguese, Arabic,
  Japanese, Chinese, Russian. More by contribution.
- Dates, numbers and sizes follow the user's locale.
- Translations are plain-text files so anyone can send one without learning Rust.

### Packaging and distribution

- **Windows:** signed installer, portable zip, winget.
- **macOS:** signed and notarised dmg (Apple Silicon and Intel), Homebrew cask.
- **Linux:** AppImage, Flatpak, `.deb`, AUR, and the Rustyard store.
- Base download under ~15 MB; add-ons fetched on request with sizes shown.
- File associations and "Open with Photoloft" on every system.
- Clean uninstall that leaves photos and the library untouched.

### Updates

- Opt-in. The default is "tell me when a new version exists" with a link, or no check at all.
- Automatic updates only when the user turns them on; signed packages; one-click rollback.
- Release notes in plain language inside the app.
- Package-manager updates (winget, Homebrew, Flatpak, apt) always work without our updater.

### Plugin and scripting API

- A small stable API for plugins: import sources, export targets, filters, tools, metadata readers.
- Plugins run in a sandbox (WASM) with permissions the user approves ("can read photos",
  "can use the network").
- Command-line tool for scripts: scan, search, export, backup, tag, run a recipe. The MCP tools
  and the CLI share the same code.
- A local read-only HTTP API behind an off-by-default switch, for home dashboards.
- Documentation with examples; a plugin list in the app, nothing installed automatically.
- Weight: the plugin host is a separate add-on.

### Quality and trust

- Unit and integration tests on every change; golden-image tests for every edit and export.
- **Fuzzing** of all image, video-container, metadata, sidecar and import-file parsers.
- Decoders in safe Rust where possible; any `unsafe` code or C library is listed and reviewed.
- Test libraries with odd files: huge, truncated, corrupt, strange names, network drives.
- Crash reports are opt-in, shown in full before sending, and contain no photo data or paths.
- Library backup before every migration; a "check and repair library" tool.
- **Reproducible builds** and published checksums; signed releases.
- Dependency audit in CI (`cargo audit`, `cargo deny`), licence check, SBOM per release.
- Every new dependency is justified by its size cost; plain Rust is preferred.
- No analytics, ever.
- Public changelog and bug tracker; a security contact and a stated fix policy.

## After 1.0: themes for 1.x and 2.x

Ordered by how much users ask, not by date. The weight budget applies to all of them.

- **1.x, depth:** more RAW cameras, faster edits, more smart-album rules, better duplicates,
  better face grouping, more export presets, more languages.
- **1.x, mobile:** iOS parity, widgets, share extensions, offline albums.
- **1.x, video:** trim, simple edits, stabilise, a highlight reel from an album (video add-on).
- **1.x, print and books:** photo books and calendars as PDF, ready for any print shop.
- **2.x, creative:** layers and masks, local adjustments (brush, gradient), healing with
  on-device models, background removal, upscaling; all optional add-ons.
- **2.x, family and teams:** several users on one self-hosted server, per-person libraries,
  shared family albums, roles.
- **2.x, archives:** file format checks, bit-rot detection, "export everything to open
  formats", scheduled integrity reports.
- **2.x, open ecosystem:** plugin gallery, community presets, theme packs, tethering parts.

## Not planned

- Ads, promotions, or "upgrade" nags inside the app.
- Accounts with us, logins, or any server of ours that holds your photos.
- Tracking, analytics, telemetry, or "anonymous" usage data.
- Cloud lock-in: every export is a plain file, every backup restorable without Photoloft.
- Selling, scanning or training on your photos, ever.
- A WebView or Electron rewrite.
- Bundling heavy parts (models, RAW engine, maps, codecs) into the base download.
- Features that need a permanent internet connection.
- Social network features: public feeds, likes, followers.
- Bundled AI models or hosted AI that we run on your photos.
- Changing or deleting original files without an explicit, confirmed request.
