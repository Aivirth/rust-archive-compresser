# 04 — Narrow header tabs and the SETTINGS tab

Status: ready-for-agent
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
