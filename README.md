# archive-compresser

A small terminal UI that turns every **first-level folder** in a directory into
its own archive, with live per-folder and overall progress.

```text
╭ ARCHIVER  ZIP ───────────────────────────────────────────────────────────────╮
│ROOT /home/me/Photos                                                          │
│OUT  /home/me/Photos/archives  ·  ZIP · deflate · root folder kept · new name │
╰──────────────────────────────────────────────────────────────────────────────╯
╭ ARCHIVING  1/3 complete · ⠹ ──────────────────────────────────────────────────╮
│     FOLDER                    FILES     SIZE       PROGRESS                  │
│                                                                              │
│  ●  camera-roll               1,248  4.20 GiB  ✓ done  3.84 GiB             │
│▸ ●  screenshots                892  1.10 GiB  ███████░░░░░  62%              │
│  ●  exports                     42  10.2 GiB  queued                         │
╰──────────────────────────────────────────────────────────────────────────────╯
╭ STATUS ──────────────────────────────────────────────────────────────────────╮
│screenshots  █████████████████░░░░░░░░░  62%  700 MiB / 1.10 GiB  ETA 4s      │
│all          █████████████░░░░░░░░░░░░░  46%  6.30 GiB / 14.1 GiB  ETA 9s     │
│↳ screenshots/2026-11-18/desktop.png                                          │
╰──────────────────────────────────────────────────────────────────────────────╯
```

## Features

- Choose which first-level folders to archive (all are selected by default).
- ZIP (deflate or store) and `.tar.gz` output.
- Folder sizes are indexed up front in the background, so byte progress, speed
  and ETA stay meaningful. The index scan can be paused, resumed or interrupted.
- Per-archive progress bars plus an overall progress bar and current file.
- Safe cancellation: dialogs stay responsive, partial files are removed, and
  archives that already finished are kept.
- Existing archives are not clobbered unless overwrite is enabled; otherwise a
  `-1`, `-2`, … suffix is added.
- Warnings for unreadable entries and skipped symlinks; errors are shown per
  folder in the results screen.

## Install

Requires Rust 1.89 or newer.

```bash
cargo install --path .
# or
cargo build --release
./target/release/archive-compresser ~/Photos
```

## Usage

```text
archive-compresser [OPTIONS] [FOLDER]
```

`FOLDER` defaults to `.`. Only folders directly inside it are listed; regular
files in the root are ignored.

| Option | Meaning |
| --- | --- |
| `-o, --output <FOLDER>` | Destination. Default: `<FOLDER>/archives` |
| `-f, --format <zip\|tar.gz>` | Archive format. Default: `zip` |
| `--store` | Store files without deflate compression (ZIP only) |
| `--overwrite` | Replace existing archives instead of choosing a free name |
| `--no-root` | Put a folder's contents at the archive root instead of nesting them under its name |
| `-h, --help` | Help |
| `-V, --version` | Version |

Examples:

```bash
# Archive each folder in ~/Photos into ~/Photos/archives/*.zip
archive-compresser ~/Photos

# Gzip tar archives, stored on another disk
archive-compresser ~/Photos --format tar.gz --output /mnt/backup/photos

# Replace prior archives and do not nest the folder name inside
archive-compresser ~/projects -o ~/backups --overwrite --no-root
```

## Keys

### While scanning folder sizes

| Key | Action |
| --- | --- |
| `p` / `space` | Pause or resume the size scan |
| `esc` | Interrupt the scan and keep the folders indexed so far |
| `q` / `ctrl-c` | Quit |

An interrupted scan can be resumed from the folder list with `s`. Folders that
have not been indexed yet are shown as `not scanned` and cannot be selected
until the scan resumes.

### Selecting folders

| Key | Action |
| --- | --- |
| `↑` / `↓`, `j` / `k` | Move |
| `space` | Toggle focused folder |
| `a` / `n` | Select all / none |
| `s` | Resume an interrupted size scan |
| `f` | Switch ZIP ↔ tar.gz |
| `c` | Toggle ZIP deflate/store |
| `b` | Toggle including the folder name as the archive root |
| `o` | Toggle overwrite |
| `d` | Change the output folder for this session |
| `r` | Change the root folder whose subfolders are listed |
| `enter` | Start archiving |
| `q` / `ctrl-c` | Quit |

### While archiving

| Key | Action |
| --- | --- |
| `esc` | Cancel the run and show results |
| `q` / `ctrl-c` | Cancel and quit after cleanup |

### Results

| Key | Action |
| --- | --- |
| `↑` / `↓`, `j` / `k` | Inspect a folder's result, warning or error |
| `enter` | Go back to folder selection |
| `q` | Quit |

## Layout rules

- The output folder is excluded from the folder list when it is a child of the
  target folder. If the output is nested deeper, its first-level ancestor is
  excluded to avoid archiving an archive that is being written.
- Press `d` while choosing folders to edit the output path without restarting.
  `~` and relative paths are accepted. If the new destination changes which
  folders are eligible, the folder list is rescanned automatically.
- Press `r` to change the root folder. The folder list is rescanned, and an
  output folder that is still on its default `<root>/archives` path follows the
  new root. A custom output location is left unchanged.
- By default an archive keeps the folder name as its root, e.g.
  `photos/day1.jpg` inside `photos.zip`. Use `--no-root` / `b` to flatten.
- Empty directories are preserved.
- ZIP cannot represent Unix symlinks. Symlinks are skipped with a warning.
  `.tar.gz` archives preserve symlinks.
- Unix permissions and modification times are retained where the format
  supports them.
- Progress is measured in input bytes, not compressed output bytes.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The code is split into:

- `src/main.rs` — CLI startup, path resolution and final shell summary.
- `src/cli.rs` — dependency-free argument parsing.
- `src/app.rs` — selection/run state machine and worker message handling.
- `src/scan.rs` — background folder-size indexer.
- `src/archive.rs` — ZIP/tar.gz writers, progress reporting and cancellation.
- `src/ui.rs` — ratatui drawing and terminal lifecycle.

## License

MIT
