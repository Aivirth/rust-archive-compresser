//! Rendering and keyboard handling for the wide Settings rail.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, BorderType, Padding, Paragraph, Widget};
use ratatui_interact::components::{
    Button, ButtonState, ButtonStyle, ButtonVariant, CheckBox, CheckBoxState, CheckBoxStyle, Input,
    InputStyle,
};

use super::state::{ClickTarget, Control, Pane, PathError, PathField, UiState};
use super::{ACCENT, BORDER, DANGER, HIGHLIGHT, MUTED, SUCCESS, TEXT, WARNING, truncate_middle};
use crate::app::{App, Phase, UiAction};
use crate::archive::{ArchiveFormat, Compression};

const LABEL_WIDTH: u16 = 10;
const ON_ACCENT: Color = Color::Rgb(8, 47, 45);

#[derive(Clone, Copy)]
enum Row {
    Control(Control),
    Output,
    Root,
    Actions,
}

const ROWS: [Row; 7] = [
    Row::Control(Control::Format),
    Row::Control(Control::Compression),
    Row::Control(Control::KeepRoot),
    Row::Control(Control::Overwrite),
    Row::Output,
    Row::Root,
    Row::Actions,
];

/// Draw the Settings rail and register its click regions.
pub fn draw(frame: &mut ratatui::Frame, app: &App, ui: &mut UiState, area: Rect) {
    ui.sync_paths(app);

    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(BORDER))
        // Keep labels, segments, and paths one cell clear of the side borders.
        .padding(Padding::horizontal(1))
        .title(ratatui::text::Line::from(Span::styled(
            " SETTINGS ",
            Style::new().fg(MUTED).add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let focused = if ui.pane == Pane::Settings {
        ui.focus.current().copied()
    } else {
        None
    };
    let rows = control_rows(inner);

    for (index, slot) in rows.into_iter().enumerate() {
        let Some(rect) = slot else {
            continue;
        };

        match ROWS[index] {
            Row::Control(control) => {
                let enabled = control_enabled(app, control);
                let row_focused = focused == Some(control);
                let buf = frame.buffer_mut();
                if row_focused {
                    buf.set_style(rect, Style::new().bg(HIGHLIGHT));
                }
                match control {
                    Control::Format => draw_format(buf, ui, rect, app, enabled, row_focused),
                    Control::Compression => {
                        draw_compression(buf, ui, rect, app, enabled, row_focused);
                    }
                    Control::KeepRoot => {
                        draw_checkbox(buf, ui, rect, app, Control::KeepRoot, row_focused);
                    }
                    Control::Overwrite => {
                        draw_checkbox(buf, ui, rect, app, Control::Overwrite, row_focused);
                    }
                    Control::Output | Control::Root => {}
                    Control::PrimaryAction | Control::SecondaryAction => {}
                }
            }
            Row::Output => draw_path(frame, ui, rect, PathField::Output, app, focused),
            Row::Root => draw_path(frame, ui, rect, PathField::Root, app, focused),
            Row::Actions => {
                let buf = frame.buffer_mut();
                draw_actions(buf, ui, rect, app, focused);
            }
        }
    }
}

/// Handle a key while the Settings pane owns focus.
pub fn handle_key(app: &mut App, ui: &mut UiState, key: KeyEvent) {
    if ui.editing.is_some() {
        handle_path_key(app, ui, key);
        return;
    }

    match key.code {
        KeyCode::Up => {
            ui.focus_previous_control();
            start_editing_for_focus(app, ui);
        }
        KeyCode::Down => {
            ui.focus_next_control();
            start_editing_for_focus(app, ui);
        }
        KeyCode::Left => {
            if start_editing(app, ui) {
                if let Some(field) = ui.editing {
                    ui.input_mut(field).move_left();
                }
            } else {
                change_segment(app, ui, false);
            }
        }
        KeyCode::Right => {
            if start_editing(app, ui) {
                if let Some(field) = ui.editing {
                    ui.input_mut(field).move_right();
                }
            } else {
                change_segment(app, ui, true);
            }
        }
        KeyCode::Enter | KeyCode::Char(' ') => {
            if path_field(ui.focus.current()).is_some() {
                ui.sync_paths(app);
                commit_path(app, ui, true);
            } else {
                activate(app, ui);
            }
        }
        KeyCode::Tab | KeyCode::BackTab => ui.toggle_pane(),
        KeyCode::Esc => escape(app, ui),
        _ => {}
    }
}

fn handle_path_key(app: &mut App, ui: &mut UiState, key: KeyEvent) {
    let Some(field) = ui.editing else {
        return;
    };
    let control = key
        .modifiers
        .contains(crossterm::event::KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(crossterm::event::KeyModifiers::ALT);

    match key.code {
        KeyCode::Esc => {
            ui.editing = None;
            ui.error = None;
            ui.sync_paths(app);
        }
        KeyCode::Enter => {
            commit_path(app, ui, true);
        }
        KeyCode::Tab | KeyCode::BackTab => {
            if commit_path(app, ui, false) {
                ui.toggle_pane();
            }
        }
        KeyCode::Up => {
            if commit_path(app, ui, false) {
                ui.focus_previous_control();
                start_editing_for_focus(app, ui);
            }
        }
        KeyCode::Down => {
            if commit_path(app, ui, false) {
                ui.focus_next_control();
                start_editing_for_focus(app, ui);
            }
        }
        KeyCode::Backspace => {
            ui.input_mut(field).delete_char_backward();
        }
        KeyCode::Delete => {
            ui.input_mut(field).delete_char_forward();
        }
        KeyCode::Left => ui.input_mut(field).move_left(),
        KeyCode::Right => ui.input_mut(field).move_right(),
        KeyCode::Home => ui.input_mut(field).move_home(),
        KeyCode::End => ui.input_mut(field).move_end(),
        KeyCode::Char('a') if control => ui.input_mut(field).move_home(),
        KeyCode::Char('e') if control => ui.input_mut(field).move_end(),
        KeyCode::Char('u') if control => ui.input_mut(field).clear(),
        KeyCode::Char(character) if !control && !alt => ui.input_mut(field).insert_char(character),
        _ => {}
    }
}

fn escape(app: &mut App, ui: &mut UiState) {
    match app.phase {
        Phase::Selecting | Phase::Finished => ui.toggle_pane(),
        Phase::Indexing => {
            let _ = app.apply_action(UiAction::StopScan);
        }
        Phase::Running => {
            let _ = app.apply_action(UiAction::Cancel);
        }
    }
}

/// Focus the output or root row and start editing it.
pub fn focus_path(app: &mut App, ui: &mut UiState, field: PathField) {
    ui.pane = Pane::Settings;
    ui.focus_control(match field {
        PathField::Output => Control::Output,
        PathField::Root => Control::Root,
    });
    ui.start_editing(app, field);
}

/// Begin editing when the focused control is a path row.
pub fn start_editing_for_focus(app: &App, ui: &mut UiState) {
    if ui.pane != Pane::Settings || ui.editing.is_some() {
        return;
    }
    if let Some(field) = path_field(ui.focus.current()) {
        ui.start_editing(app, field);
    }
}

fn start_editing(app: &App, ui: &mut UiState) -> bool {
    let Some(field) = path_field(ui.focus.current()) else {
        return false;
    };
    ui.start_editing(app, field);
    true
}

fn path_field(control: Option<&Control>) -> Option<PathField> {
    match control {
        Some(Control::Output) => Some(PathField::Output),
        Some(Control::Root) => Some(PathField::Root),
        _ => None,
    }
}

/// Commit the working copy. Returns whether navigation may continue.
fn commit_path(app: &mut App, ui: &mut UiState, keep_editing: bool) -> bool {
    let Some(field) = ui.editing else {
        return true;
    };
    let input = ui.input(field).text().to_owned();
    let action = match field {
        PathField::Output => UiAction::SetOutputDir(input),
        PathField::Root => UiAction::SetRootDir(input),
    };

    match app.apply_action(action) {
        Ok(()) => {
            ui.error = None;
            if app.phase != Phase::Selecting {
                ui.editing = None;
                ui.pane = Pane::Folders;
                ui.sync_phase(app);
                return false;
            }
            if keep_editing {
                ui.sync_paths(app);
                ui.editing = Some(field);
                ui.input_mut(field).move_end();
            } else {
                ui.editing = None;
                ui.sync_paths(app);
            }
            true
        }
        Err(error) => {
            ui.error = Some(PathError {
                field,
                message: format!("{error:#}"),
            });
            false
        }
    }
}

/// Commit an in-progress path edit before a mouse click is handled.
/// Returns whether the click may continue to its target.
pub fn commit_editing(app: &mut App, ui: &mut UiState) -> bool {
    ui.editing.is_none() || commit_path(app, ui, false)
}

/// Activate a clicked settings control.
///
/// Segmented clicks choose the clicked segment; path clicks start editing;
/// checkboxes toggle and action buttons run.
pub fn handle_click(app: &mut App, ui: &mut UiState, target: ClickTarget) {
    match target {
        ClickTarget::Segment(Control::Format, second) => {
            ui.pane = Pane::Settings;
            ui.focus_control(Control::Format);
            let format = if second {
                ArchiveFormat::TarGz
            } else {
                ArchiveFormat::Zip
            };
            let _ = app.apply_action(UiAction::SetFormat(format));
        }
        ClickTarget::Segment(Control::Compression, second) => {
            ui.pane = Pane::Settings;
            ui.focus_control(Control::Compression);
            if app.format == ArchiveFormat::Zip {
                let compression = if second {
                    Compression::Store
                } else {
                    Compression::Deflate
                };
                let _ = app.apply_action(UiAction::SetCompression(compression));
            }
        }
        ClickTarget::Segment(control, _) => {
            ui.pane = Pane::Settings;
            ui.focus_control(control);
        }
        ClickTarget::Control(control) => {
            ui.pane = Pane::Settings;
            ui.focus_control(control);
            match control {
                Control::Output if app.phase == Phase::Selecting => {
                    ui.start_editing(app, PathField::Output);
                }
                Control::Root if app.phase == Phase::Selecting => {
                    ui.start_editing(app, PathField::Root);
                }
                Control::Output | Control::Root => {}
                _ => activate(app, ui),
            }
            ui.sync_phase(app);
        }
        // Tabs and table rows are handled by the caller in `ui::handle_mouse`.
        ClickTarget::FoldersTab
        | ClickTarget::SettingsTab
        | ClickTarget::Row(_)
        | ClickTarget::Marker(_) => {}
    }
}

fn control_enabled(app: &App, control: Control) -> bool {
    match control {
        Control::PrimaryAction | Control::SecondaryAction => true,
        Control::Compression => app.phase == Phase::Selecting && app.format == ArchiveFormat::Zip,
        Control::Format
        | Control::KeepRoot
        | Control::Overwrite
        | Control::Output
        | Control::Root => app.phase == Phase::Selecting,
    }
}

/// Place the seven rows inside the pane.
///
/// Seven inner rows fit exactly. Extra rows become one blank after the
/// compression group and one before the action row; any further space stays at
/// the bottom.
fn control_rows(inner: Rect) -> [Option<Rect>; 7] {
    let extra = inner.height.saturating_sub(7);
    let blank_after_compression = extra >= 1;
    let blank_before_action = extra >= 2;
    let after_compression = u16::from(blank_after_compression);
    let before_action = u16::from(blank_before_action);
    let offsets = [
        0,
        1,
        2 + after_compression,
        3 + after_compression,
        4 + after_compression,
        5 + after_compression,
        6 + after_compression + before_action,
    ];

    std::array::from_fn(|index| {
        let y = inner.y + offsets[index];
        (y < inner.bottom()).then(|| Rect::new(inner.x, y, inner.width, 1))
    })
}

fn draw_format(
    buf: &mut Buffer,
    ui: &mut UiState,
    rect: Rect,
    app: &App,
    enabled: bool,
    row_focused: bool,
) {
    draw_label(buf, rect, "Format", enabled, row_focused);
    let area = value_area(rect);
    if area.width == 0 {
        return;
    }

    if enabled {
        draw_segments(
            buf,
            ui,
            area,
            Control::Format,
            [
                ("ZIP", app.format == ArchiveFormat::Zip),
                ("tar.gz", app.format == ArchiveFormat::TarGz),
            ],
            row_focused,
        );
    } else {
        draw_disabled_value(buf, area, format_label(app.format));
    }
}

fn draw_compression(
    buf: &mut Buffer,
    ui: &mut UiState,
    rect: Rect,
    app: &App,
    enabled: bool,
    row_focused: bool,
) {
    draw_label(buf, rect, "Compress", enabled, row_focused);
    let area = value_area(rect);
    if area.width == 0 {
        return;
    }

    if app.format == ArchiveFormat::TarGz {
        draw_disabled_value(buf, area, "gzip");
    } else if enabled {
        draw_segments(
            buf,
            ui,
            area,
            Control::Compression,
            [
                ("deflate", app.compression == Compression::Deflate),
                ("store", app.compression == Compression::Store),
            ],
            row_focused,
        );
    } else {
        draw_disabled_value(buf, area, app.compression.label());
    }
}

fn draw_segments(
    buf: &mut Buffer,
    ui: &mut UiState,
    area: Rect,
    control: Control,
    options: [(&'static str, bool); 2],
    row_focused: bool,
) {
    let [left, right] =
        Layout::horizontal([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)]).areas(area);

    for (index, (rect, (label, selected))) in [left, right].into_iter().zip(options).enumerate() {
        let state = ButtonState::toggled(selected);
        let region = Button::new(label, &state)
            .style(segment_style(row_focused))
            .render_stateful(rect, buf);
        ui.clicks
            .register(region.area, ClickTarget::Segment(control, index == 1));
    }
}

fn draw_checkbox(
    buf: &mut Buffer,
    ui: &mut UiState,
    area: Rect,
    app: &App,
    control: Control,
    row_focused: bool,
) {
    let (label, checked) = match control {
        Control::KeepRoot => ("Keep folder name", app.include_root),
        Control::Overwrite => ("Overwrite existing", app.overwrite),
        _ => return,
    };
    let enabled = control_enabled(app, control);

    let mut state = CheckBoxState::new(checked);
    state.enabled = enabled;
    state.focused = row_focused && enabled;
    let style = CheckBoxStyle::ascii()
        .focused_fg(ACCENT)
        .unfocused_fg(if enabled { TEXT } else { MUTED })
        .disabled_fg(MUTED)
        .checked_fg(SUCCESS);

    let region = CheckBox::new(label, &state)
        .style(style)
        .render_stateful(area, buf);
    if enabled {
        ui.clicks
            .register(region.area, ClickTarget::Control(control));
    }
}

fn draw_path(
    frame: &mut ratatui::Frame,
    ui: &mut UiState,
    rect: Rect,
    field: PathField,
    app: &App,
    focused: Option<Control>,
) {
    let enabled = app.phase == Phase::Selecting;
    let editing = ui.editing == Some(field);
    let has_error = ui.error.as_ref().is_some_and(|error| error.field == field);
    let row_focused = focused
        == Some(match field {
            PathField::Output => Control::Output,
            PathField::Root => Control::Root,
        });
    if row_focused {
        frame
            .buffer_mut()
            .set_style(rect, Style::new().bg(HIGHLIGHT));
    }

    let label_area = Rect::new(rect.x, rect.y, LABEL_WIDTH.min(rect.width), 1);
    let label_style = if has_error {
        Style::new().fg(DANGER).add_modifier(Modifier::BOLD)
    } else if !enabled {
        Style::new().fg(MUTED)
    } else if row_focused {
        Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(TEXT)
    };
    frame.render_widget(
        Paragraph::new(Span::styled(field.label(), label_style)),
        label_area,
    );

    let area = value_area(rect);
    if area.width == 0 {
        return;
    }

    let state = ui.input_mut(field);
    state.enabled = enabled;
    state.focused = editing;
    let text_color = if has_error {
        DANGER
    } else if enabled {
        TEXT
    } else {
        MUTED
    };
    let control = match field {
        PathField::Output => Control::Output,
        PathField::Root => Control::Root,
    };

    if editing {
        let style = InputStyle::default()
            .text_fg(text_color)
            .cursor_fg(if has_error { DANGER } else { ACCENT });
        let region = Input::new(ui.input(field))
            .with_border(false)
            .style(style)
            .render_stateful(frame, area);
        if enabled {
            ui.clicks
                .register(region.area, ClickTarget::Control(control));
        }
    } else {
        // Unfocused paths keep both ends visible with middle truncation; the
        // crate input would show only the tail around the end cursor.
        let text = truncate_middle(ui.input(field).text(), area.width as usize);
        frame.render_widget(
            Paragraph::new(Span::styled(text, Style::new().fg(text_color))),
            area,
        );
        if enabled {
            ui.clicks.register(area, ClickTarget::Control(control));
        }
    }
}

fn draw_actions(
    buf: &mut Buffer,
    ui: &mut UiState,
    area: Rect,
    app: &App,
    focused: Option<Control>,
) {
    let secondary = secondary_action(app);
    let (primary_area, secondary_area) = match secondary {
        Some(_) => {
            let [left, right] =
                Layout::horizontal([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)]).areas(area);
            (left, Some(right))
        }
        None => (area, None),
    };

    let (label, tone) = primary_action(app);
    let state = button_state(focused == Some(Control::PrimaryAction));
    let region = Button::new(label, &state)
        .style(action_style(tone))
        .render_stateful(primary_area, buf);
    ui.clicks
        .register(region.area, ClickTarget::Control(Control::PrimaryAction));

    if let (Some((label, tone)), Some(area)) = (secondary, secondary_area) {
        let state = button_state(focused == Some(Control::SecondaryAction));
        let region = Button::new(label, &state)
            .style(action_style(tone))
            .render_stateful(area, buf);
        ui.clicks
            .register(region.area, ClickTarget::Control(Control::SecondaryAction));
    }
}

fn draw_label(buf: &mut Buffer, rect: Rect, text: &'static str, enabled: bool, focused: bool) {
    let area = Rect::new(rect.x, rect.y, LABEL_WIDTH.min(rect.width), 1);
    let style = if !enabled {
        Style::new().fg(MUTED)
    } else if focused {
        Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(TEXT)
    };
    Paragraph::new(Span::styled(text, style)).render(area, buf);
}

fn draw_disabled_value(buf: &mut Buffer, area: Rect, text: &str) {
    Paragraph::new(Span::styled(text, Style::new().fg(MUTED))).render(area, buf);
}

fn value_area(rect: Rect) -> Rect {
    let label = LABEL_WIDTH.min(rect.width);
    Rect::new(
        rect.x.saturating_add(label),
        rect.y,
        rect.width.saturating_sub(label),
        1,
    )
}

fn format_label(format: ArchiveFormat) -> &'static str {
    match format {
        ArchiveFormat::Zip => "ZIP",
        ArchiveFormat::TarGz => "tar.gz",
    }
}

fn primary_action(app: &App) -> (&'static str, Color) {
    match app.phase {
        Phase::Indexing => (
            if app.scan_paused {
                "Resume scan"
            } else {
                "Pause scan"
            },
            ACCENT,
        ),
        Phase::Selecting => ("Start archiving", ACCENT),
        Phase::Running => ("Cancel", DANGER),
        Phase::Finished => ("Archive again", ACCENT),
    }
}

fn secondary_action(app: &App) -> Option<(&'static str, Color)> {
    (app.phase == Phase::Indexing).then_some(("Stop scan", WARNING))
}

fn primary_action_for(phase: Phase) -> UiAction {
    match phase {
        Phase::Indexing => UiAction::ToggleScanPause,
        Phase::Selecting => UiAction::Start,
        Phase::Running => UiAction::Cancel,
        Phase::Finished => UiAction::ResetForSelection,
    }
}

fn button_state(focused: bool) -> ButtonState {
    ButtonState {
        focused,
        ..ButtonState::default()
    }
}

fn segment_style(row_focused: bool) -> ButtonStyle {
    ButtonStyle {
        variant: ButtonVariant::Toggle,
        focused_fg: ON_ACCENT,
        focused_bg: ACCENT,
        unfocused_fg: TEXT,
        unfocused_bg: if row_focused { HIGHLIGHT } else { Color::Reset },
        disabled_fg: MUTED,
        pressed_fg: ON_ACCENT,
        pressed_bg: ACCENT,
        toggled_fg: ON_ACCENT,
        toggled_bg: ACCENT,
    }
}

fn action_style(tone: Color) -> ButtonStyle {
    ButtonStyle {
        variant: ButtonVariant::SingleLine,
        focused_fg: ON_ACCENT,
        focused_bg: tone,
        unfocused_fg: tone,
        unfocused_bg: HIGHLIGHT,
        disabled_fg: MUTED,
        pressed_fg: ON_ACCENT,
        pressed_bg: tone,
        toggled_fg: ON_ACCENT,
        toggled_bg: tone,
    }
}

fn change_segment(app: &mut App, ui: &UiState, next: bool) {
    let Some(control) = ui.focus.current().copied() else {
        return;
    };

    match control {
        Control::Format => {
            let format = if next {
                ArchiveFormat::TarGz
            } else {
                ArchiveFormat::Zip
            };
            let _ = app.apply_action(UiAction::SetFormat(format));
        }
        Control::Compression if app.format == ArchiveFormat::Zip => {
            let compression = if next {
                Compression::Store
            } else {
                Compression::Deflate
            };
            let _ = app.apply_action(UiAction::SetCompression(compression));
        }
        _ => {}
    }
}

fn activate(app: &mut App, ui: &UiState) {
    let Some(control) = ui.focus.current().copied() else {
        return;
    };

    let result = match control {
        Control::Format => app.apply_action(UiAction::SetFormat(app.format.next())),
        Control::Compression => {
            if app.format == ArchiveFormat::Zip {
                app.apply_action(UiAction::SetCompression(app.compression.next()))
            } else {
                Ok(())
            }
        }
        Control::KeepRoot => app.apply_action(UiAction::ToggleIncludeRoot),
        Control::Overwrite => app.apply_action(UiAction::ToggleOverwrite),
        Control::Output | Control::Root => Ok(()),
        Control::PrimaryAction => app.apply_action(primary_action_for(app.phase)),
        Control::SecondaryAction => app.apply_action(UiAction::StopScan),
    };
    let _ = result;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_rows_fit_exactly_at_height_seven() {
        let rows = control_rows(Rect::new(0, 0, 30, 7));
        let ys = rows.iter().flatten().map(|rect| rect.y).collect::<Vec<_>>();

        assert!(rows.iter().all(Option::is_some));
        assert_eq!(ys, (0..7).collect::<Vec<_>>());
    }

    #[test]
    fn extra_rows_become_blanks_around_the_groups() {
        let rows = control_rows(Rect::new(0, 0, 30, 9));
        let ys = rows.iter().flatten().map(|rect| rect.y).collect::<Vec<_>>();

        assert!(rows.iter().all(Option::is_some));
        assert_eq!(ys, [0, 1, 3, 4, 5, 6, 8]);
    }

    fn temp_app(folders: &[&str]) -> (tempfile::TempDir, App) {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("root");
        let mut paths = Vec::new();
        for folder in folders {
            let path = root.join(folder);
            std::fs::create_dir_all(&path).unwrap();
            paths.push(path);
        }
        let mut app = App::new(
            root.clone(),
            temp.path().join("archives"),
            paths,
            crate::app::Settings {
                format: ArchiveFormat::Zip,
                compression: Compression::Deflate,
                overwrite: false,
                include_root: true,
            },
        )
        .unwrap();
        app.shutdown();
        app.phase = Phase::Selecting;
        (temp, app)
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, crossterm::event::KeyModifiers::NONE)
    }

    fn editing_output(app: &App) -> UiState {
        let mut ui = UiState::new();
        ui.sync_phase(app);
        ui.pane = Pane::Settings;
        ui.focus_control(Control::Output);
        ui.start_editing(app, PathField::Output);
        ui
    }

    #[test]
    fn enter_commits_a_valid_path_and_keeps_editing() {
        let (temp, mut app) = temp_app(&["alpha"]);
        let mut ui = editing_output(&app);
        let new_output = temp.path().join("new-output");
        ui.input_mut(PathField::Output)
            .set_text(new_output.display().to_string());

        handle_key(&mut app, &mut ui, key(KeyCode::Enter));

        assert_eq!(ui.editing, Some(PathField::Output));
        assert!(ui.error.is_none());
        assert_eq!(app.output_dir, std::fs::canonicalize(&new_output).unwrap());
    }

    #[test]
    fn esc_reverts_the_working_copy() {
        let (_temp, mut app) = temp_app(&["alpha"]);
        let mut ui = editing_output(&app);
        ui.input_mut(PathField::Output).set_text("/somewhere/else");

        handle_key(&mut app, &mut ui, key(KeyCode::Esc));

        assert_eq!(ui.editing, None);
        assert!(ui.error.is_none());
        ui.sync_paths(&app);
        assert_eq!(ui.output_input.text, app.output_dir.display().to_string());
    }

    #[test]
    fn an_invalid_path_keeps_the_focus_and_the_error() {
        let (_temp, mut app) = temp_app(&["alpha"]);
        let output = app.output_dir.clone();
        let mut ui = editing_output(&app);
        ui.input_mut(PathField::Output).clear();

        handle_key(&mut app, &mut ui, key(KeyCode::Down));

        assert_eq!(ui.focus.current(), Some(&Control::Output));
        assert_eq!(ui.editing, Some(PathField::Output));
        assert!(ui.error.is_some());
        assert_eq!(app.output_dir, output);
    }

    #[test]
    fn moving_focus_commits_first() {
        let (_temp, mut app) = temp_app(&["alpha"]);
        let mut ui = editing_output(&app);

        handle_key(&mut app, &mut ui, key(KeyCode::Down));

        assert_eq!(ui.focus.current(), Some(&Control::Root));
        assert_eq!(ui.editing, Some(PathField::Root));
        assert!(ui.error.is_none());
    }

    #[test]
    fn a_reindexing_commit_returns_focus_to_the_table() {
        let (temp, mut app) = temp_app(&["alpha"]);
        let other = temp.path().join("other");
        std::fs::create_dir_all(other.join("beta")).unwrap();
        let mut ui = editing_output(&app);
        ui.pane = Pane::Settings;
        ui.focus_control(Control::Root);
        ui.start_editing(&app, PathField::Root);
        ui.input_mut(PathField::Root)
            .set_text(other.display().to_string());

        handle_key(&mut app, &mut ui, key(KeyCode::Enter));

        assert_eq!(app.phase, Phase::Indexing);
        assert_eq!(ui.pane, Pane::Folders);
        assert_eq!(ui.editing, None);
        app.shutdown();
    }
}
