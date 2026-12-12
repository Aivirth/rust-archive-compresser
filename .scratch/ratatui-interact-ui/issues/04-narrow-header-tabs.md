# 04 — Narrow header tabs and the SETTINGS tab

Status: resolved
Type: task
Blocked by: 03

## Context

Wide terminals now have a real **Settings pane**, but narrow terminals still use
the old layout. This issue makes the same pane available below 90×20 without
spending a row on a tab bar and without breaking the 56×16 minimum.

## Scope

- Extend the layout planner to choose by width, height, and **Pane**:
  - `Wide` when `width >= 90 && height >= 20`: table + pane side by side.
  - `Narrow { pane: Folders }`: table + status.
  - `Narrow { pane: Settings }`: pane only, no status.
- Use `UiState.pane` as the single source of truth for the visible narrow tab;
  do not add a second tab state.
- Render `FOLDERS · SETTINGS` in the header's top border, left-aligned after the
  title, with the active tab using the accent colours. Keep the format label in
  the title. Compute the tab rectangles so issue 05 can register them.
- Tab/Shift+Tab:
  - Wide: toggle between the table and the pane.
  - Narrow: switch the visible tab and focus. Entering `SETTINGS` restores
    `last_control`; entering `FOLDERS` focuses the table.
- `SETTINGS` tab: the pane fills the content area, the status panel is hidden,
  and notices/path errors render in the footer's second line.
- `FOLDERS` tab: unchanged table + status.
- Header inner text: keep the combined `DIR root → out` line when
  `height < 20`, and the two `ROOT`/`OUT` lines otherwise.
- Footer: context-sensitive per pane and phase; keep it to two rows and
  truncate at 56 columns.
- Esc in the pane during `Selecting` or `Finished` switches to the `FOLDERS`
  tab and focuses the table. During `Indexing`/`Running`, `esc` keeps its global
  meaning.
- When a phase change leaves `Selecting` in narrow mode, switch to `FOLDERS` so
  progress is visible; in wide mode keep the pane if the focused control still
  exists.
- Add `TestBackend` tests:
  - 56×16 `FOLDERS`: tabs visible, table draws.
  - 56×16 `SETTINGS`: all seven rows visible and no `STATUS` panel.
  - 89×24 and 90×19 are narrow; 90×20 is wide.
  - 90×20 wide still draws the table and pane.

## Acceptance criteria

- At 56×16 both tabs work, the table keeps its current six-row box on
  `FOLDERS`, and the `SETTINGS` tab fits all seven controls.
- The active tab is visually distinct and keyboard switching is immediate.
- No terminal size down to 56×16 panics or loses a control.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, and
  `cargo fmt --check` pass.

## Notes

- Wide mode must not render the header tabs.
- Do not implement mouse clicks on the tabs yet; issue 05 registers the
  rectangles.

## Comments

`layout::plan(area, pane)` now returns a `Mode` (`Wide`, `NarrowFolders`,
`NarrowSettings`) alongside the areas; `UiState.pane` is the only tab state.
On the narrow `SETTINGS` tab the pane fills the content area (11 rows, 9 inner
at 56×16) and the status area is zero-sized; `FOLDERS` keeps the existing
table + status layout.

The header's top border carries `FOLDERS · SETTINGS` after the
`ARCHIVER <format>` title in narrow mode, with the active tab in accent
colours. Tab rectangles are computed during `draw_header` and stored on
`UiState` (`folders_tab`/`settings_tab`) for issue 05; no clicks yet. Wide
mode renders no tabs and clears stale rectangles. Header inner text is unified:
two `ROOT`/`OUT` lines whenever the header has two inner rows, otherwise the
combined `DIR` line, and the old settings summary is gone from the header.

Tab/Shift+Tab and `d`/`r` now work at every size: Tab switches the narrow tab
(and restores `last_control` via `toggle_pane`), and `d`/`r` jump to the path
inputs, which also restores path editing on narrow terminals. The event loop
records the layout width on `UiState` before `sync_phase`, so a phase change
leaving `Selecting` in narrow mode switches back to `FOLDERS`; wide mode keeps
the pane when the focused control survives.

The narrow settings footer uses short plain hints and puts path errors (danger)
and notices (warning) on its second line in place of the status panel. The
footer paragraph no longer wraps, so lines truncate at the area width and the
footer always stays two rows at 56 columns.

One adjacent fix: unfocused path rows now render with middle truncation as the
spec requires, instead of the crate `Input`'s tail-around-cursor window, which
hid the start of long paths. Editing rows still use the crate `Input`, and
both register the same click region for issue 05.

Verification: `cargo test` (62 passed; new planner mode tests, narrow/wide
phase-focus tests, `TestBackend` 56×16 FOLDERS and SETTINGS smoke tests, Tab
and `d` routing tests), `cargo clippy --all-targets -- -D warnings`,
`cargo fmt --check`, plus a visual dump of both narrow screens at 56×16.
