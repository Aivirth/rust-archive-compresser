# 02 — Wide settings pane with interactive controls

Status: ready-for-agent
Type: task
Blocked by: 01

## Context

With the foundation in place, this issue replaces the wide layout's one-line
settings summary with a real **Settings pane**. Narrow terminals keep the
current layout until issue 04.

## Scope

- Add `src/ui/layout.rs` with a pure planner:
  - `wide` when `width >= 90 && height >= 20`
  - `narrow` otherwise
  - return the header, content, table, settings-pane, status, and footer areas
  - unit-test the boundaries: 90×20 wide, 89×24 narrow, 90×19 narrow, 56×16
    narrow
- Add `src/ui/settings.rs` and render the pane at 32 columns including its
  border, with the seven rows from the spec:
  `Format`, `Compress`, `Keep folder name`, `Overwrite existing`, `OUT`,
  `ROOT`, action row.
- Use compact controls: segmented rows built from the crate's `Button`, the
  crate's `CheckBox`, and the action button. Do not use `Select`.
- Paths are read-only truncated text in this issue; issue 03 makes them inputs.
- Implement interaction for the five non-path controls:
  - Tab/Shift+Tab toggles between table and pane; entering the pane restores
    `last_control` or focuses `Format`.
  - Up/Down moves between controls, wrapping.
  - Left/Right changes the focused segment.
  - Enter/Space toggles a checkbox, chooses the other segment, or runs the
    action.
  - Esc returns to the table in `Selecting` and `Finished`; in `Indexing` and
    `Running` it keeps its global scan/cancel meaning.
- Rebuild the focus list when the phase changes:
  - `Selecting`: all five controls.
  - `Indexing`: `PrimaryAction` (Pause/Resume) and `SecondaryAction` (Stop).
  - `Running`, `Finished`: `PrimaryAction` only.
  If the focused control disappears, focus the table.
- Add `App::apply_action(&mut self, action: UiAction) -> Result<()>` and
  `UiAction` for: `SetFormat`, `SetCompression`, `ToggleIncludeRoot`,
  `ToggleOverwrite`, `Start`, `Cancel`, `ToggleScanPause`, `StopScan`,
  `ResetForSelection`. Path actions arrive in issue 03. Route
  `App::handle_key` through the same actions so there is one behaviour path.
  The method sets `App.notice` for informational results and returns `Err` only
  for path failures.
- Disable settings outside `Selecting`; keep the action row live.
- Wide header: title plus `ROOT`/`OUT`, drop the duplicate settings summary.
- Wide footer: after the pane list above; table focus keeps the existing hints
  plus `tab settings`. Narrow keeps the current header/footer until issue 04.
- Mirror `f`/`c`/`b`/`o` table shortcuts into the pane values immediately.

## Acceptance criteria

- At 90×20 the pane shows all seven rows with exactly seven inner rows, and all
  five controls are keyboard-operable.
- At 89×24 and 90×19 the current layout still draws and works.
- Format updates the header title; format and compression update the existing
  run behaviour; compression is disabled and shows `gzip` when the format is
  `tar.gz`.
- The action row shows the correct label per phase and triggers start, pause,
  stop, cancel, and archive-again.
- `TestBackend` smoke test at 90×20 finds the pane labels and the table.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, and
  `cargo fmt --check` pass.

## Notes

- Remove the temporary `#![allow(dead_code)]` from `src/ui/state.rs`.
- Keep the existing palette and table/status drawing.
- Do not implement mouse handling yet.
