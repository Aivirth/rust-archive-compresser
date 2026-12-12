# archive-compresser

A small terminal UI that turns every **first-level folder** in a directory into
its own archive, with live per-folder and overall progress.

```text
╭ ARCHIVER  ZIP ─────────────────────────────────────────────────────────────────────────╮
│ROOT /home/me/Photos                                                                    │
│OUT  /home/me/Photos/archives                                                           │
╰────────────────────────────────────────────────────────────────────────────────────────╯
╭ FOLDERS  2 of 3 selected · 5.42 GiB ───────────────────╮╭ SETTINGS ────────────────────╮
│   FOLDER                             PROGRESS          ││Format        ZIP     tar.gz  │
│  ●  camera-roll                       ✓ done           ││Compress    deflate    store  │
│▸ ●  screenshots                      █████░ 62%        ││[x] Keep folder name          │
│  ●  exports                          queued            ││[ ] Overwrite existing        │
│                                                        ││OUT       /home/me/Photos/arch…│
│                                                        ││ROOT      /home/me/Photos     │
│                                                        ││        Start archiving       │
╰────────────────────────────────────────────────────────╯╰──────────────────────────────╯
╭ STATUS ────────────────────────────────────────────────────────────────────────────────╮
│SELECTED 2 of 3 folders  ·  5.42 GiB  ·  2 archives                                     │
│↳ screenshots  ·  892 files  ·  1.10 GiB  ·  screenshots.zip                            │
│ZIP · deflate · root folder kept · new name if exists                                   │
╰────────────────────────────────────────────────────────────────────────────────────────╯
```

## Features

- Choose which first-level folders to archive (all are selected by default).
- All archive settings — format, compression, root-folder handling, overwrite,
  and the root/output paths — are visible, editable controls in a **Settings
  pane**, with keyboard focus navigation and mouse support. Single-letter
  shortcuts keep working as accelerators while the folder table is focused.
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

Download a prebuilt archive from the GitHub Releases page:
Linux and macOS get a `.tar.gz`, Windows a `.zip`, each containing the
`rust-archive-compresser` binary (plus this README and the LICENSE).
Verify it against `SHA256SUMS.txt` from the same release if you like.

Or build from source — requires Rust 1.89 or newer:

```bash
cargo install --path .
# or
cargo build --release
./target/release/rust-archive-compresser ~/Photos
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
| `tab` | Show the Settings pane |
| `d` | Focus the output-folder input in the Settings pane |
| `r` | Focus the root-folder input in the Settings pane |
| `enter` | Start archiving |
| `q` / `ctrl-c` | Quit |

### Settings pane

| Key | Action |
| --- | --- |
| `tab` / `shift+tab` | Switch between the folder table and the Settings pane |
| `↑` / `↓` | Move between controls (wrapping) |
| `←` / `→` | Choose a segment in the format/compression rows |
| `enter` / `space` | Toggle a checkbox, choose the other segment, commit a path, or run the action button |
| `esc` | Return to the folder table (while indexing or archiving, `esc` still stops the scan or cancels the run) |

Focusing a path input starts editing it: `←`/`→`, `Home`/`End`, `Backspace`,
`Delete`, `ctrl-a`/`ctrl-e`, and `ctrl-u` edit the text (`q` types `q` instead
of quitting). `enter` commits and stays on the row with the canonical path;
`esc` reverts to the current path. Moving focus away with `↑`/`↓` or `tab`
commits first — an invalid path keeps focus and shows the error. If a commit
changes the eligible folders, the app reindexes and focus returns to the
folder table.

### Mouse

Clicks work throughout: header tabs switch panes, a table row focuses the
table and moves the cursor, the first four columns of a row toggle that
folder's selection, and clicking a setting focuses and activates it (a
segmented row chooses the clicked segment). Clicking away from a path input
commits it first, exactly like `enter`. The mouse wheel over the folder table
moves the cursor three rows per notch. Hold `Shift` while dragging to select
text natively.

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
- Terminals at least 90×20 wide show the folder table and the Settings pane
  side by side. Smaller terminals use `FOLDERS` / `SETTINGS` tabs in the
  header's top border: the Settings tab fills the content area and hides the
  status panel (notices and path errors move to the footer's second line).
  The smallest supported size is 56×16, where both tabs remain fully usable.
- Press `d` while choosing folders to edit the output path in the Settings
  pane, or `r` for the root path. `~` and relative paths are accepted; a
  successful commit stores the canonical path. If the new path changes which
  folders are eligible, the folder list is rescanned (reindexed) automatically
  and focus returns to the folder table. An invalid path keeps the edited text
  and shows the error without changing the app.
- An output folder that is still on its default `<root>/archives` path follows
  a new root. A custom output location is left unchanged.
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
- `src/ui/mod.rs` — terminal lifecycle, event routing, and shared drawing.
- `src/ui/state.rs` — pane/control focus, click regions, and path editing state.
- `src/ui/layout.rs` — pure wide/narrow layout planner.
- `src/ui/settings.rs` — Settings pane rendering and keyboard/mouse handling.

## License

MIT
