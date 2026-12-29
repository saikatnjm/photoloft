# Changelog

## [0.3.0] - 2026-12-29

### New
- **Import from Google Photos**: open your Google Takeout .zip files (or the unzipped folder). Photos are copied into year folders with their real dates; favourites become stars, albums come across, captions and people are kept, and things you deleted in Google Photos are skipped. The Takeout files are never changed, and running it again copies only what is missing.
- **iPhone (HEIC) and camera RAW photos**: RAW files from Canon, Nikon, Sony, Fuji, Panasonic, Pentax, DNG and more show the camera's own full-size preview, with their real dates. HEIC uses your system's decoder (built into macOS; on Linux install libheif-examples; on Windows the free HEIF Image Extensions).
- **Albums** that never move your files: create them in the sidebar, add photos by right-click or drag and drop.
- **Ratings, colour labels, tags and captions**: keys 0–5 rate, 6–9 label, Ctrl+K tags; nested tags like Places/Dhaka; captions under the photo.
- **Search filters**: `tag:beach`, `rating:>=4`, `label:red`, `year:2021`, `starred`, `album:"Best of"`; words also find captions and tags.
- **Timeline view**: photos by day and month, with a scrubber to jump through the years.
- **Compare** 2–4 photos side by side (C) with synced zoom; rate, label or trash the one you're looking at.
- **Loupe**: hold Z (or the middle mouse button) in the viewer for a 100% magnifier.
- **Smart albums**: save a search ("rating:>=4 tag:family year:2019") as an album that keeps itself up to date.
- **Batch rename** (F2): patterns with {date}, {time}, {n:3}, {name} and {folder}, a live preview, sidecars renamed too, never replaces an existing file, Undo. Stars, tags and albums stay.
- **Settings** (Ctrl+,): System / Light / Dark theme, thumbnail size, start view, Trash confirmation.
- **Light theme**. "System" follows the desktop's light/dark style, also on GNOME.
- **Update check**: once a day at most, a quiet "Update now" bar when a new version is out; switch it off in Settings or About (then no network use at all).
- Site: the download button picks your system; new install page and one-line installers for Linux, macOS and Windows.

### Fixed
- A renamed or moved photo keeps its stars, edits, albums and tags.
- A folder that can't be read for a moment no longer loses its photos' stars, edits and albums.
- "1 photo" and "1 folder" instead of "1 photos".
- Windows: backups always ended with "Access is denied"; fixed.
- Windows: moving to the Recycle Bin could delete for good when the Bin was off or full; Windows now warns first.
- Backups never overwrite files written by another computer or library, even when names differ only in letter case; each library keeps its own copy of the library file.
- Backups keep the older copy of a photo that changed, in "Previous versions", so a damaged original can no longer replace the good copy.
- The duplicate finder rechecks every file before anything goes to the Trash, and prefers keeping photos you rated, labelled, captioned, tagged or put in albums.
- Ratings, tags and albums survive a rescan that was stopped part way, or one that finishes right after Undo.
- Exports report a full disk instead of leaving a cut-off file; a broken link in the export folder no longer hangs the export.
- Google Photos import: a damaged zip stops the import before anything is copied; Pixel motion videos get the right date.
- Double-click in the viewer toggles fit / 100% (it closed the viewer).
- Arrows in tooltips and hints showed as empty boxes (the fonts have no arrow glyphs).
- Idle CPU: no more busy repaints from the slideshow, huge windows, or holding an arrow key.

## [0.2.0] - 2026-12-24

The first downloadable release.

### New
- **Backup** to a USB drive, a NAS or any folder. Only new and changed photos are copied, nothing is ever deleted there, your stars and edits are saved too, and it can run by itself when the drive is plugged in.
- **Find duplicates**: exact copies and similar shots, side by side. The best copy is kept for you; the rest go to the Trash in one click.
- **Move to Trash with Undo**: Delete, right-click or the toolbar. Ctrl+Z brings photos back with their stars and edits. Nothing is ever deleted for good.
- **Slideshow** with soft crossfades, and **fullscreen** viewing (F).
- **Batch export**: resize, choose quality, rename as you go. Never overwrites a file.
- **Zoom**: mouse wheel or pinch around the pointer, drag to look around, double-click to fit. Ctrl+wheel resizes thumbnails.
- **Info panel**: size, megapixels, camera, lens and exposure, file dates.
- **Multi-select**: Ctrl/Shift-click, drag a box, Ctrl+A; star, rotate, export or trash them all.
- **Sort** by date taken, created or modified, name or size, either way.
- The sidebar shows which folder you are looking at, with a smooth glide between folders.

### Changed
- A new look: a drawn icon set, clearer buttons, calmer spacing and better contrast.

## [0.1.0] - 2026-12-22

First version: fast library of your folders, thumbnails, viewer, basic fixes (I'm Feeling Lucky, crop, fill light, effects), stars, Picasa `.picasa.ini` stars and edits read.
