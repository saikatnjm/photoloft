# Security

## Reporting a vulnerability

Please don't open a public issue for a security problem. Use GitHub's
[private vulnerability reporting](https://github.com/saikatnjm/photoloft/security/advisories/new)
instead. You'll get a reply as soon as possible, and credit in the release notes if you'd like it.

## What Photoloft can access

So you can judge the risk:

- **Your photos.** Photoloft reads the folders you add. Edits, stars and albums stay in its own
  library: it never writes into a photo. A photo moves only when you ask: *Move to Trash* (the
  system's own, with Undo) and *Rename* (never over another file, with Undo). Exports and Google
  Photos imports are new files.
- **Backups.** Only to the place you choose. Nothing there is deleted, and the older copy of a photo
  that changed is kept in `Previous versions`.
- **Its own files.** The library index in your app-data folder and thumbnails in your cache
  folder. The thumbnails are safe to delete. The library holds your stars, edits, tags and albums.
- **One network request.** Once a day at most it asks GitHub for the latest version number. It sends
  nothing about you or your photos, and a switch in Settings turns it off; then Photoloft never
  connects to the internet. No accounts, no analytics.
- **No admin rights.** Everything runs as your user.
