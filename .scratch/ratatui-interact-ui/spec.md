# Interactive settings UI

Status: ready-for-agent

## Problem

The six **Archive settings** are only reachable through single-letter shortcuts
(`f`, `c`, `b`, `o`, `d`, `r`) and appear as a one-line summary. There is no
focus model, no mouse support, and no way to discover the settings without
reading the README.

## Goal

Expose the **Archive settings** as visible, editable controls with keyboard
focus and mouse support, without losing the existing keyboard-first workflow or
the custom **Folder table**.

## Decisions

- Adopt `ratatui-interact = "0.5"` from crates.io with default features off.
  Keep every import inside `src/ui`.
- Keep the custom **Folder table** and status bar. Do not migrate to
  `ListPicker`, `TreeView`, or `FileExplorer`.
- Add a **Settings pane** in wide terminals; use header tabs in narrow ones.
- Pane-level focus: Tab switches panes; Up/Down moves controls; Enter/Space
  activates; Esc returns to the table.
- Compact controls: one-line segmented rows for format and compression,
  checkboxes, borderless path inputs, one action row. Do not use the crate's
  three-row `Select`.
- `UiState` owns focus, click regions, and path working copies. `App` stays
  domain state and exposes actions.
- Keep the existing palette. Do not adopt `Theme` / `ColorPalette` presets.
- See `docs/adr/0001-adopt-ratatui-interact.md`.

## Layout modes

A terminal is **wide** when `width >= 90 && height >= 20`. Everything else is
**narrow**.

### Wide

- Header: 4 rows. Title ` ARCHIVER <format> ` and two inner lines, `ROOT` and
  `OUT`. The old format/compression/root/overwrite summary is removed.
- Content: **Folder table** on the left, **Settings pane** on the right, 32
  columns wide including its border.
- Status: 5 rows. Footer: 2 rows.
- At `height == 20` the pane has 7 inner rows, exactly the seven controls; no
  blank rows. Taller terminals add one blank row after the compression group and
  one before the action row.

```
╭ ARCHIVER ZIP ──────────────────────────────────────────────╮
│ROOT /home/me/Photos                                        │
│OUT  /home/me/Photos/archives                               │
╰────────────────────────────────────────────────────────────╯
╭ FOLDERS ──────────────────────────────╮╭ SETTINGS ──────────────────╮
│     FOLDER                PROGRESS    ││Format      ZIP  tar.gz     │
│  ●  camera-roll           ✓ done      ││Compress    deflate  store  │
│▸ ●  screenshots          █████░ 62%   ││[x] Keep folder name        │
│  ●  exports              queued       ││[ ] Overwrite existing      │
│                                       ││OUT  /home/me/Photos/archiv…│
│                                       ││ROOT /home/me/Photos        │
│                                       ││     [ Start archiving ]    │
╰───────────────────────────────────────╯╰────────────────────────────╯
╭ STATUS ────────────────────────────────────────────────────╮
│…                                                           │
╰────────────────────────────────────────────────────────────╯
```

The sketch is illustrative; the exact table columns follow the existing
compact/full rules.

### Narrow

- Tabs are embedded in the header's top border: `FOLDERS · SETTINGS`, with the
  active tab highlighted. No extra row is spent on a tab bar.
- `FOLDERS` tab: the existing table + status + footer.
- `SETTINGS` tab: the **Settings pane** fills the content area and the status
  panel is hidden. Notices and path errors move to the footer's second line.
- Header is 3 rows when `height < 20`, otherwise 4. At 56×16 the `FOLDERS` tab
  keeps the current 6-row table; the `SETTINGS` tab has 11 content rows (9 inner)
  and fits all seven controls with two spare rows.

## Settings pane

Rows, top to bottom:

| Row | Control | Render |
| --- | --- | --- |
| 1 | Format | label `Format`, segmented `ZIP` / `tar.gz` |
| 2 | Compression | label `Compress`, segmented `deflate` / `store` |
| 3 | Keep root | checkbox `Keep folder name` |
| 4 | Overwrite | checkbox `Overwrite existing` |
| 5 | Output | label `OUT`, borderless one-line input |
| 6 | Root | label `ROOT`, borderless one-line input |
| 7 | Action | one or two buttons, phase-dependent |

- The selected segment uses the accent colour; the focused row gets the
  highlight background and an accent label, matching the table's focus style.
- Checkboxes use bracket symbols `[x]` / `[ ]`.
- Unfocused paths use middle truncation; the focused input scrolls horizontally
  to keep the cursor visible.
- When the format is `tar.gz`, the compression row shows muted `gzip` text and
  does not respond to activation. The existing `c` notice stays when the table
  is focused.
- Outside `Selecting`, all settings controls are disabled (muted) and only the
  action row is interactive.

### Actions by phase

| Phase | Action row |
| --- | --- |
| Indexing | `Pause scan` / `Resume scan`, and `Stop scan` |
| Selecting | `Start archiving` |
| Running | `Cancel` |
| Finished | `Archive again` |

The existing global keys keep their meaning: `esc` stops the scan while
indexing and cancels while running, regardless of the focused pane.

## Focus and keys

### Global

- `ctrl-c` quits, except that during a run it cancels and quits after cleanup
  (existing behaviour).
- `q` quits unless a path input is being edited (then it types `q`).

### Folder table

All existing shortcuts keep working when the table is focused: `↑/↓`, `j/k`,
`Home/End`, `g/G`, `space`, `a`, `n`, `f`, `c`, `b`, `o`, `d`, `r`, `s`,
`enter`, `q`. `f`/`c`/`b`/`o` write through to the **Settings pane**
immediately. `d`/`r` focus the corresponding path input in the pane.
`tab` enters the **Settings pane**.

### Settings pane

- `tab` / `shift+tab`: return to the **Folder table**. In narrow mode this also
  switches the visible tab. Entering the pane from the table restores the last
  focused control, or `Format` the first time.
- `↑/↓`: previous/next control, wrapping at the ends.
- `←/→`: choose a segment in a segmented row.
- `enter` / `space`: activate the focused control (toggle a checkbox, choose the
  other segment, commit an input, run the action).
- `esc`: in `Selecting` and `Finished`, return focus to the table. In
  `Indexing` and `Running`, `esc` keeps its global meaning.
- Focusing a path input starts editing. Moving focus away (`↑/↓`, `tab`, or a
  click elsewhere) commits first; an invalid path keeps focus and shows the
  error. `esc` reverts and keeps focus.
- Inside a path input: `←/→`, `Home/End`, `Backspace`, `Delete`,
  `ctrl-a`/`ctrl-e`, `ctrl-u`; `enter` commits and stays editing; `esc` reverts.

### Path commit

- `enter` resolves `~` and relative paths, creates the output folder when
  needed, canonicalises it, and rediscovers folders.
- If the folder list changes, the app reindexes and the phase becomes
  `Indexing`; the pane becomes read-only and focus returns to the table.
- On success the input text is replaced with the canonical path.
- On failure the input keeps the text, stays focused, and shows the error in
  `STATUS` (wide) or the footer's second line (narrow settings). The row is
  tinted with the danger colour.

## Mouse

Mouse capture is enabled for the whole run and disabled on exit and in the panic
hook.

- Left click on a header tab: switch tab (narrow).
- Left click on a table row: focus the table and move the cursor to that row.
- Left click on the row's first four columns: toggle that **Folder**'s
  selection.
- Left click on a setting: focus it and activate it (choose the clicked segment,
  toggle the checkbox, focus the input, run the action).
- Clicking away from an editing path input commits it first, like `enter`; an
  invalid path keeps focus and shows the error.
- Wheel over the table moves the cursor three rows per notch, which scrolls the
  view; it does not change pane focus.
- No double-click actions; clicking the table header, status, or footer is a
  no-op.

## Header, status, footer

- Header: title + `ROOT`/`OUT`; in narrow mode the title also carries the tabs.
  The duplicate settings summary is gone.
- Status: unchanged content in wide mode and on the narrow `FOLDERS` tab.
- Footer: context-sensitive. Table focused shows the existing shortcuts plus
  `tab settings`; the pane focused shows `↑↓ control · ←→ value · enter
  activate · esc folders`; phase-specific hints replace the table hints where
  relevant. Two rows maximum.

## Architecture

### Files

- `src/ui/mod.rs`: terminal lifecycle, run loop, event routing, shared
  header/table/status/footer drawing.
- `src/ui/state.rs`: `UiState`, `Pane`, `Control`, `PathField`, `PathError`,
  `ClickTarget`, focus synchronisation, path working copies.
- `src/ui/layout.rs`: pure layout planner and breakpoint tests.
- `src/ui/settings.rs`: **Settings pane** rendering and keyboard/mouse handling.

`src/ui.rs` becomes `src/ui/mod.rs` in issue 01.

### UiState

```rust
pub struct UiState {
    pub pane: Pane,
    pub focus: FocusManager<Control>,
    pub clicks: ClickRegionRegistry<ClickTarget>,
    pub output_input: InputState,
    pub root_input: InputState,
    pub editing: Option<PathField>,
    pub error: Option<PathError>,
    last_phase: Phase,
    last_control: Control,
}

pub struct PathError {
    pub field: PathField,
    pub message: String,
}
```

`Control` is `Format | Compression | KeepRoot | Overwrite | Output | Root |
PrimaryAction | SecondaryAction`. The focus list is rebuilt when `Phase`
changes:

- `Selecting`: all except `SecondaryAction`.
- `Indexing`: `PrimaryAction`, `SecondaryAction`.
- `Running`, `Finished`: `PrimaryAction`.

If the focused control disappears, focus returns to the table. Else it is
restored by `last_control`.

Widget visuals are derived from `App` each frame: checkbox `checked`, segmented
selection, button labels and enabled state. There is no second copy of the
settings values in `UiState`.

### App actions

`App` exposes a single action entry point instead of making its internals
public:

```rust
pub enum UiAction {
    SetFormat(ArchiveFormat),
    SetCompression(Compression),
    ToggleIncludeRoot,
    ToggleOverwrite,
    SetOutputDir(String),
    SetRootDir(String),
    Start,
    Cancel,
    ToggleScanPause,
    StopScan,
    ResetForSelection,
}

impl App {
    pub fn apply_action(&mut self, action: UiAction) -> Result<()>;
}
```

It sets `App.notice` for notices and returns `Err` for path failures; the UI
surfaces the error on the field. Existing `App::handle_key` routes table
shortcuts to the same actions.

### Event routing

```text
ctrl-c ────────────────────────────────► App (cancel/quit semantics)
editing a path ────────────────────────► path editor
tab / shift+tab ───────────────────────► toggle pane
pane == Settings ──────────────────────► settings handler
otherwise ─────────────────────────────► App::handle_key
```

Mouse events go through `ui.clicks.handle_click(column, row)`; the registry is
cleared and repopulated at the start of every draw.

### Rendering and click regions

- The table row rectangles are derived from the table's inner area, its header
  row plus bottom margin, and `TableState::offset()`.
- Header-tab rectangles are derived from the rendered title spans using
  ratatui's line width.
- The settings controls return click regions from the crate's widgets; segmented
  options and the action row register one region per button.

## Testing

- `layout::plan`: wide at 90×20, narrow at 89×24, narrow at 90×19, narrow at
  56×16.
- `UiState`: pane toggle, focus wrap, phase rebuild, last-control restore,
  path commit/revert, input sync.
- `App::apply_action`: settings write-through, path errors, phase transitions
  (use `tempfile` for path tests).
- `TestBackend` smoke tests:
  - 56×16 `FOLDERS`: tabs visible, table draws.
  - 56×16 `SETTINGS`: all seven labels visible, no `STATUS` panel.
  - 90×20 wide: table and pane both draw.
  - `Finished` wide: `Archive again` visible.
- No snapshot crate and no new dev-dependency.

## Delivery

Five focused commits, each compiling and passing tests:

1. Dependency, `UiState`, event plumbing, file split. No visual change.
2. Wide **Settings pane**: layout, compact controls, phase actions, header/footer.
3. Inline path inputs replace the modal editor.
4. Narrow header tabs and the `SETTINGS` tab.
5. Mouse capture, click regions, tests, README and glossary updates.

The ADR is written before issue 01.

## Non-goals

- Persisting settings between sessions.
- New archive formats or settings.
- Migrating the table, status bar, or progress bars to crate widgets.
- Theme presets or dark/light switching.
- Double-click actions.
- Changing archive semantics or worker behaviour.

## Acceptance

- All six **Archive settings** are visible and editable from the UI in every
  terminal size down to 56×16.
- Every existing keyboard shortcut still works when the table is focused.
- The app starts, scans, archives, cancels, and finishes exactly as before.
- Mouse clicks and wheel work in a real terminal.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, and
  `cargo fmt --check` pass.
