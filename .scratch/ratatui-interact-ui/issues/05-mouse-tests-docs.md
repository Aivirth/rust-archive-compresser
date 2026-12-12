# 05 — Mouse, tests, and documentation

Status: resolved
Type: task
Blocked by: 04

## Context

Keyboard focus and both layouts are in place. This issue adds the mouse layer,
closes the test gaps, and updates the docs so the new UI is discoverable.

## Scope

- Enable mouse capture with `EnableMouseCapture` in `run()` and disable it on
  every exit path: normal teardown, terminal setup failure, and the panic hook.
- Route `Event::Mouse` to `UiState`.
- Clear the click registry at the start of every draw and register:
  - header tab rectangles (narrow only)
  - table row rectangles and marker rectangles (wide and narrow `FOLDERS`)
  - each visible settings control, segmented option, path input, and action
    button
- Click behaviour:
  - Tab click switches `Pane` and, in narrow mode, the visible tab.
  - Row click focuses the table and moves the cursor to that row.
  - Marker click (first four columns) toggles the **Folder**'s **Selection** and
    focuses the table. Register the marker before the row: the registry returns
    the first registered match.
  - Setting click focuses and activates it; a segmented click chooses the
    clicked segment.
  - Clicking away from an editing path input commits first; an invalid path
    consumes the click, keeps focus, and shows the error.
  - Wheel over the table moves the cursor three rows, which scrolls the view; it
    does not change pane focus and does not commit an input.
  - No double-click actions. Clicks on the header/status/footer (outside tabs)
    are no-ops.
- Derive row rectangles from the table's inner area, the header row plus its
  bottom margin, and `TableState::offset()` after rendering. Marker rectangle is
  the first four columns of the row.
- Derive tab rectangles from the rendered title spans using ratatui's line
  width. Only register the tabs that are visible.
- Tests:
  - `layout::plan` boundaries: 90×20 wide, 89×24 narrow, 90×19 narrow, 56×16
    narrow.
  - `UiState` focus/phase/path tests from issues 02–03 still pass.
  - `TestBackend` smoke tests for 56×16 both tabs and 90×20 wide.
  - Row-rectangle helper with offset 0 and a scrolled offset.
  - Click routing: marker beats row; clicking away commits; invalid commit
    consumes the click.
- Update `README.md`:
  - Features: settings pane, focus navigation, mouse.
  - Keys: keep the table tables, add a **Settings pane** table (Tab, arrows,
    Enter/Space, Esc, path editing) and a mouse note.
  - Layout rules: wide breakpoint 90×20, narrow header tabs, 56×16 behaviour,
    path commit/reindex semantics.
  - Replace the ASCII screenshot with a wide-layout version that shows the
    **Settings pane**.
  - Development: list `src/ui/mod.rs`, `state.rs`, `layout.rs`, `settings.rs`.
- Verify `GLOSSARY.md` uses **Pane**, **Focus**, **Settings pane**, and
  **Folder table** consistently with the implementation.
- Review `docs/adr/0001-adopt-ratatui-interact.md`; update it if the implemented
  design diverges (for example, wheel behaviour or control composition).

## Acceptance criteria

- Clicking tabs, rows, markers, checkboxes, segments, inputs, and action buttons
  does what the spec says in a real terminal.
- Mouse capture is always released, including on errors and panics.
- Every new behaviour has a unit or `TestBackend` test where practical.
- README keys and layout rules match the app, and the screenshot shows the pane.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, and
  `cargo fmt --check` pass.

## Notes

- Do not add a snapshot crate or any new dev-dependency.
- Manual smoke test in a real terminal: wide and narrow sizes, both tabs, path
  edit and commit, mouse click-away, wheel, and a full archive run.

## Comments

Mouse capture is enabled in `run()` and released on normal teardown, on both
terminal-setup failure paths, and in the panic hook. `Event::Mouse` routes to
`handle_mouse`: left clicks resolve through the per-frame click registry
(marker regions registered before rows, header tabs registered in narrow
mode, and every settings control including per-segment targets), and the
wheel over the table moves the cursor three rows without changing pane focus
or committing a path edit. Clicking away from an editing path commits first;
an invalid path (or a reindexing commit) consumes the click and keeps focus.

Row rectangles come from `visible_rows(inner, offset, total)`, derived from
the table inner area, header row plus bottom margin, and
`TableState::offset()` after rendering.

One implementation note: segmented clicks register a distinct
`ClickTarget::Segment(control, second)` so the clicked option can be chosen
instead of merely toggling.

Docs: README gained the settings-pane and mouse keys, layout rules for the
90×20 breakpoint and 56×16 minimum, path commit semantics, a wide-layout
screenshot showing the Settings pane, and the `src/ui/` file list.
`GLOSSARY.md` already used Pane/Focus/Settings pane/Folder table
consistently and needed no change. The ADR gained two consequences recording
the wheel behaviour and control composition as implemented.

Verification: `cargo test` (71 passed; new `visible_rows` offset tests and
click-routing tests for marker-vs-row, row focus, segment choice, checkbox,
narrow tabs, click-away commit, invalid-commit consumption, and wheel),
`cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`. Also smoked
the built binary under a PTY at 90×20: mouse capture enable/disable sequences
present, clean exit on `q`, and an SGR mouse click on the `tar.gz` segment
switched the header format.
