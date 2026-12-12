//! Rendering and keyboard handling for the wide Settings rail.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, BorderType, Paragraph, Widget};
use ratatui_interact::components::{
    Button, ButtonState, ButtonStyle, ButtonVariant, CheckBox, CheckBoxState, CheckBoxStyle,
};

use super::state::{ClickTarget, Control, Pane, UiState};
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
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(BORDER))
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
    let buf = frame.buffer_mut();

    for (index, slot) in rows.into_iter().enumerate() {
        let Some(rect) = slot else {
            continue;
        };

        match ROWS[index] {
            Row::Control(control) => {
                let enabled = control_enabled(app, control);
                let row_focused = focused == Some(control);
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
                    Control::PrimaryAction | Control::SecondaryAction => {}
                }
            }
            Row::Output => draw_path(
                buf,
                rect,
                "OUT",
                &app.output_dir.display().to_string(),
                app.phase == Phase::Selecting,
            ),
            Row::Root => draw_path(
                buf,
                rect,
                "ROOT",
                &app.root.display().to_string(),
                app.phase == Phase::Selecting,
            ),
            Row::Actions => draw_actions(buf, ui, rect, app, focused),
        }
    }
}

/// Handle a key while the Settings pane owns focus.
pub fn handle_key(app: &mut App, ui: &mut UiState, key: KeyEvent) {
    match key.code {
        KeyCode::Up => ui.focus_previous_control(),
        KeyCode::Down => ui.focus_next_control(),
        KeyCode::Left => change_segment(app, ui, false),
        KeyCode::Right => change_segment(app, ui, true),
        KeyCode::Enter | KeyCode::Char(' ') => activate(app, ui),
        KeyCode::Esc => match app.phase {
            Phase::Selecting | Phase::Finished => ui.toggle_pane(),
            Phase::Indexing => {
                let _ = app.apply_action(UiAction::StopScan);
            }
            Phase::Running => {
                let _ = app.apply_action(UiAction::Cancel);
            }
        },
        _ => {}
    }
}

fn control_enabled(app: &App, control: Control) -> bool {
    match control {
        Control::PrimaryAction | Control::SecondaryAction => true,
        Control::Compression => app.phase == Phase::Selecting && app.format == ArchiveFormat::Zip,
        Control::Format | Control::KeepRoot | Control::Overwrite => app.phase == Phase::Selecting,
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

    for (rect, (label, selected)) in [left, right].into_iter().zip(options) {
        let state = ButtonState::toggled(selected);
        let region = Button::new(label, &state)
            .style(segment_style(row_focused))
            .render_stateful(rect, buf);
        ui.clicks
            .register(region.area, ClickTarget::Control(control));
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

fn draw_path(buf: &mut Buffer, rect: Rect, label: &'static str, value: &str, active: bool) {
    let label_area = Rect::new(rect.x, rect.y, LABEL_WIDTH.min(rect.width), 1);
    Paragraph::new(Span::styled(label, Style::new().fg(ACCENT))).render(label_area, buf);

    let area = value_area(rect);
    if area.width == 0 {
        return;
    }
    let text = truncate_middle(value, area.width as usize);
    Paragraph::new(Span::styled(
        text,
        Style::new().fg(if active { TEXT } else { MUTED }),
    ))
    .render(area, buf);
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
}
