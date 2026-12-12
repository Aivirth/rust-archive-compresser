# Adopt ratatui-interact for the settings UI

The TUI was keyboard-only: the **Archive settings** were reachable only through
single-letter shortcuts and summarised as one line, with no focus model and no
mouse support. We decided to adopt `ratatui-interact` 0.5 for focus management,
click regions, text inputs, checkboxes, and buttons, while keeping the custom
**Folder table** and status bar and using compact one-line controls instead of
the crate's three-row `Select`. The crate is isolated behind `src/ui`; `App`
keeps domain state and `UiState` owns interaction state.

## Considered Options

- **Hand-rolled focus and input.** No new dependency, but it would reimplement
  focus order, hit-testing, cursor handling, and Unicode-aware text editing.
- **`rat-focus` + `tui-input`.** Smaller focused crates, but the click-region and
  ready-made control story is thinner and would still need composition work.
- **Full migration to crate widgets.** `ListPicker`, `FileExplorer`, and
  `Progress` cannot model the table's per-folder columns, live byte progress,
  warnings, and result states without losing behaviour.
- **A modal settings dialog.** Keeps the layout unchanged, but hides the
  settings behind another mode, which conflicts with the goal of exposing them.
- **The crate's `Select`.** Always renders a three-row bordered box; two of them
  plus bordered inputs do not fit the 90×20 rail budget or the 56×16 minimum.
  Compact segmented rows show both choices and cost one row.

## Consequences

- New transitive dependencies (`regex`, `unicode-width`) and ratatui's default
  features are enabled (no duplicate crossterm version).
- The crate is young, so it stays behind the `ui` module and can be replaced
  without touching `App`.
- Mouse capture trades native drag-to-select for click support; Shift-drag
  remains the escape hatch.
- Segmented rows are crate `Button`s in their toggle variant; checkboxes,
  borderless path inputs, and action buttons come from the crate as well. The
  folder table, status bar, and progress rendering stay custom.
- The mouse wheel moves the folder cursor three rows per notch instead of
  driving a separate scroll offset, so one cursor state drives table
  scrolling regardless of which pane is focused.
- The layout becomes responsive, so wide and narrow boundary cases need
  `TestBackend` smoke tests.
