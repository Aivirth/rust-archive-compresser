# 01 — Foundation: dependency, UiState, event plumbing

Status: resolved
Type: task
Blocked by: —

## Context

The crate is not a dependency yet, and the UI has no interaction state. This
issue creates the seam later issues build on, without changing what the user
sees. See `.scratch/ratatui-interact-ui/spec.md` and
`docs/adr/0001-adopt-ratatui-interact.md`.

## Scope

- Add `ratatui-interact = { version = "0.5", default-features = false }` to
  `Cargo.toml`. Do not enable `filesystem`, `clipboard`, `markdown`, or
  `theme-serde`.
- Convert `src/ui.rs` into `src/ui/mod.rs`. Keep the existing drawing and
  terminal-lifecycle code there for now.
- Add `src/ui/state.rs` with:
  - `Pane { Folders, Settings }`
  - `Control` for the controls that exist in issue 02
    (`Format | Compression | KeepRoot | Overwrite | PrimaryAction |
    SecondaryAction`)
  - `ClickTarget` covering tabs, table rows, row markers, and controls
  - `UiState` holding `pane`, `focus: FocusManager<Control>`,
    `clicks: ClickRegionRegistry<ClickTarget>`, `last_phase`, `last_control`
  - `sync_phase(&mut self, app: &App)` that rebuilds the focus list by phase
    and restores `last_control` when possible
- Thread `&mut UiState` through `run`, `event_loop`, and `draw`. In this issue
  `draw` may ignore it (`_ui`).
- Change the event loop to match `Event::Key` and `Event::Mouse`; the mouse arm
  is a no-op and mouse capture stays disabled.
- Keep `App::handle_key` as the key handler. Do not intercept Tab yet and do not
  change the header, table, status, footer, or settings behaviour.
- Confine `ratatui_interact` imports to `src/ui/**`.
- Add unit tests for `UiState::new` and the phase focus lists.

The new state is intentionally unused until issue 02. Put
`#![allow(dead_code)]` at the top of `src/ui/state.rs` with a comment saying it
is removed in issue 02, so `-D warnings` stays green.

## Acceptance criteria

- The application behaves exactly as before: same keys, drawing, scanning,
  archiving, cancellation, and results.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, and
  `cargo fmt --check` pass.
- No file outside `src/ui` imports `ratatui_interact`.
- `UiState` unit tests cover the focus lists for all four phases.

## Notes

- Keep the existing `PathEditor` and `PathTarget` in `app.rs`; issue 03 removes
  them.
- Do not add the path inputs to `UiState` yet.

## Comments

Landed as `src/ui/mod.rs` + `src/ui/state.rs`, with `ratatui-interact 0.5.4`
(default features off) in `Cargo.toml`. `run`/`event_loop`/`draw` now carry
`&mut UiState`; `draw` ignores it and mouse capture stays off.

`sync_phase(&App)` is a thin wrapper over `rebuild_focus(Phase)`, which lets the
phase focus lists be tested without constructing an `App` (its `new` spawns a
scan thread). Focus restore works as specified: a surviving `last_control` keeps
focus, a lost one sends focus back to the table.

Verification: `cargo test` (33 passed, 9 new in `ui::state`),
`cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and
`cargo tree -d` (no duplicate `crossterm`/`ratatui`).
