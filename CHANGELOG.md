# Changelog

## [Unreleased]

### New
- **Import from Google Photos**: open your Google Takeout .zip files (or the unzipped folder). Photos are copied into year folders with their real dates; favourites become stars, albums come across, captions and people are kept, and things you deleted in Google Photos are skipped. The Takeout files are never changed, and running it again copies only what is missing.
- **iPhone (HEIC) and camera RAW photos**: RAW files from Canon, Nikon, Sony, Fuji, Panasonic, Pentax, DNG and more show the camera's own full-size preview, with their real dates. HEIC uses your system's decoder (built into macOS; on Linux install libheif-examples; on Windows the free HEIF Image Extensions).
- **Albums** that never move your files: create them in the sidebar, add photos by right-click or drag and drop.
- **Ratings, colour labels, tags and captions**: keys 0–5 rate, 6–9 label, Ctrl+K tags; nested tags like Places/Dhaka; captions under the photo.
- **Search filters**: `tag:beach`, `rating:>=4`, `label:red`, `year:2021`, `starred`, `album:"Best of"`; words also find captions and tags.
- **Timeline view**: photos by day and month, with a scrubber to jump through the years.

### Fixed
- A renamed or moved photo keeps its stars, edits, albums and tags.
- A folder that can't be read for a moment no longer loses its photos' stars, edits and albums.
- "1 photo" and "1 folder" instead of "1 photos".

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
