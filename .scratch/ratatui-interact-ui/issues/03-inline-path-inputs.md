# 03 — Inline path inputs

Status: resolved
Type: task
Blocked by: 02

## Context

The root and output paths are the last settings still edited through a modal
dialog. This issue moves them into the **Settings pane** and removes the bespoke
editor.

## Scope

- Extend `UiState` with:
  - `output_input: InputState`
  - `root_input: InputState`
  - `editing: Option<PathField>` where
    `PathField = Output | Root`
  - `error: Option<PathError>` carrying the field and message
- Add `Output` and `Root` to the `Selecting` focus list between `Overwrite` and
  `PrimaryAction`; the pane now has seven focusable controls.
- Add `UiAction::SetOutputDir(String)` and `UiAction::SetRootDir(String)`.
  `App::apply_action` delegates to the existing `change_output_dir` /
  `change_root` logic, sets the notice on success, and returns the error on
  failure.
- Remove `PathTarget`, `PathEditor`, `App.path_editor`, `open_path_editor`,
  `handle_path_editor_key`, and `apply_path_editor` from `app.rs`.
- Remove `draw_path_editor` and the `path_editor` branch from the UI. Remove the
  old `path_editor_edits_at_cursor` test.
- Render the pane's `OUT` and `ROOT` rows with the crate's borderless `Input`.
- Intercept `d` and `r` while the table is focused (and the phase is
  `Selecting`): focus the corresponding row and start editing. Other table keys
  continue to go through `App::handle_key`.
- Editing rules:
  - Focusing a path row starts editing.
  - `←/→`, `Home/End`, `Backspace`, `Delete`, `ctrl-a`, `ctrl-e`, `ctrl-u`, and
    plain characters edit the working copy. `ctrl-c` still quits; other
    `ctrl`/`alt` combinations are ignored so they cannot trigger table
    shortcuts.
  - `enter` commits and stays on the row.
  - `esc` reverts to the app's current path, clears the error, and stays.
  - `↑/↓` and `tab` commit before moving focus; an invalid path keeps focus and
    shows the error.
  - A successful commit that restarts indexing clears `editing` and moves focus
    to the table.
- Synchronise text from `App` when the row is not editing (startup, revert, phase
  reset) and after a successful commit (canonical path). Never overwrite the
  working copy while editing.
- Show path errors in `STATUS` (wide) or the footer's second line (narrow
  settings), and tint the row with the danger colour.
- Add tests for commit, revert, invalid input, and focus movement. Path-action
  tests may build an `App` with a `tempfile::TempDir` and call `shutdown`; if
  that is too heavy, extract the resolve/discover part of `change_*` into a
  pure helper and test that instead.

## Acceptance criteria

- The modal path editor is gone; no `PathEditor` or `PathTarget` remains.
- `d`/`r` focus the corresponding input; Enter applies; Esc reverts.
- Committing a path that changes the eligible folders reindexes and moves focus
  to the table, exactly like the old editor.
- Invalid paths keep the working copy, show the error, and do not change the
  app.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, and
  `cargo fmt --check` pass.

## Notes

- Side effects from a successful commit (reindex notice, folder list changes)
  are already handled by `change_output_dir` / `change_root`; do not duplicate
  them in the UI.

## Comments

The modal editor is gone: `PathTarget`, `PathEditor`, `App.path_editor`, and the
`draw_path_editor` popup were removed from `app.rs` and `ui/mod.rs`. `OUT` and
`ROOT` now render through the crate's borderless `Input` and are the fifth and
sixth entries in the `Selecting` focus list, before the primary action.

`UiState` owns `output_input`/`root_input`, `editing: Option<PathField>`, and
`error: Option<PathError>`. Paths mirror `App` every frame unless their row is
being edited; `d`/`r` (wide, table focus, `Selecting`) jump straight into the
corresponding input. Focusing a path row via Up/Down also starts editing.

Commit rules are as specified: Enter commits and keeps editing with the
canonical path; Esc reverts and stays; Up/Down/Tab commit before moving, and an
invalid path keeps focus and shows the error. A commit that restarts indexing
clears editing, returns the pane to the table, and lets `sync_phase` rebuild
focus. Path errors appear on the status line's last row with the row tinted in
the danger colour.

One deviation: `d`/`r` are intercepted only in the wide layout. Narrow terminals
have no Settings pane until issue 04, so path editing is temporarily unavailable
there (it was modal before this issue). Issue 04 is expected to restore it.

Verification: `cargo test` (54 passed; new commit, revert, invalid-input,
focus-movement, reindex-focus, and d/r tests), `cargo clippy --all-targets -- -D
warnings`, `cargo fmt --check`.
