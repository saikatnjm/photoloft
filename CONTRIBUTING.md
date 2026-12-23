# Contributing to Photoloft

Thanks for helping. Photoloft is meant for everyone, including people who will never read
this file, so the two things that matter most are: it must stay **simple to use**, and it must
stay **small and fast**.

## Reporting a problem

Open an [issue](https://github.com/saikatnjm/photoloft/issues/new/choose) and pick
**Bug report**. A screenshot and roughly how many photos you have make most problems easy to fix.

## Working on the code

Photoloft is plain Rust (stable) with [egui](https://github.com/emilk/egui) for the window and
SQLite for the library index.

```bash
git clone https://github.com/saikatnjm/photoloft.git && cd photoloft
cargo run
```

On Linux you may need `libxkbcommon-dev libwayland-dev libgl1-mesa-dev`. Builds use 4 jobs
(`.cargo/config.toml`) so your computer stays usable while Rust compiles.

To try it without touching your real library, keep everything in a scratch folder:

```bash
PHOTOLOFT_HOME=/tmp/photoloft-test cargo run
```

`PHOTOLOFT_SHOT=shot.png` saves a screenshot once the window has settled and quits
(`PHOTOLOFT_SHOT_OPEN=1` opens the first photo first). Use it for pull requests that change
what you see.

### Where things are

| Path | What it does |
|---|---|
| `src/main.rs` | Starts the window |
| `src/app.rs` | The library window: folders, the photo grid, the status bar, the folders dialog |
| `src/viewer.rs` | The photo viewer, the Basic fixes panel and Export |
| `src/edits.rs` | Non-destructive edits: the recipe and how it is applied |
| `src/library.rs` | The SQLite index and the folder scanner |
| `src/thumbs.rs` | Thumbnail workers and the thumbnail cache |
| `src/picasa.rs` | Reads old `.picasa.ini` files |
| `src/theme.rs` | Colours and spacing ("graphite & coral") |
| `src/paths.rs` | Where Photoloft keeps its index and cache on each system |
| `docs/` | The website |

### Before opening a pull request

```bash
cargo test
cargo clippy -- -D warnings
```

The same checks run on Windows, macOS and Linux for every pull request.

- **Never write to the user's photo files.** Edits are recipes; exports are new files.
- **Keep it light.** No new dependency without a good reason, nothing that blocks the window,
  heavy work on background threads at low priority.
- **Plain words in the UI.** "Back up now", not "Sync to remote".
- Keep changes small and focused, and say how you tested them.
