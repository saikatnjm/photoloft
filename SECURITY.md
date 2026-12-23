# Security

## Reporting a vulnerability

Please don't open a public issue for a security problem. Use GitHub's
[private vulnerability reporting](https://github.com/saikatnjm/photoloft/security/advisories/new)
instead. You'll get a reply as soon as possible, and credit in the release notes if you'd like it.

## What Photoloft can access

So you can judge the risk:

- **Your photos, read only.** Photoloft reads the folders you add. It never writes to, moves or
  deletes your photo files. Exports are new files in `Pictures/Photoloft Exports`.
- **Its own files.** The library index in your app-data folder and thumbnails in your cache
  folder. Both are safe to delete; Photoloft makes them again.
- **No network.** Photoloft v0.1 never connects to the internet. No accounts, no analytics.
  When backup arrives, it will connect only to the destinations you add yourself.
- **No admin rights.** Everything runs as your user.
