use std::io;
use std::panic;
use std::time::Duration;

use anyhow::{Context, Result};
use crossterm::cursor;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Constraint, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Paragraph, Row, Table};
use ratatui::{Frame, Terminal};

use crate::app::{App, Folder, Phase, Status};
use crate::archive::ArchiveFormat;

mod layout;
mod settings;
mod state;

use state::{ClickTarget, Control, Pane, PathField, UiState};

const ACCENT: Color = Color::Rgb(94, 234, 212);
const TEXT: Color = Color::Rgb(228, 228, 231);
const MUTED: Color = Color::Rgb(113, 113, 122);
const BORDER: Color = Color::Rgb(63, 63, 70);
const SUCCESS: Color = Color::Rgb(134, 239, 172);
const WARNING: Color = Color::Rgb(253, 224, 71);
const DANGER: Color = Color::Rgb(248, 113, 113);
const INFO: Color = Color::Rgb(125, 211, 252);
const HIGHLIGHT: Color = Color::Rgb(39, 39, 42);
const EMPTY_BAR: Color = Color::Rgb(82, 82, 91);

const TICK: Duration = Duration::from_millis(80);

pub fn run(mut app: App) -> Result<App> {
    install_panic_hook();
    enable_raw_mode().context("could not enable raw terminal mode")?;

    let mut stdout = io::stdout();
    if let Err(error) = execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        cursor::Hide
    ) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), DisableMouseCapture);
        return Err(error).context("could not enter alternate screen");
    }

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = match Terminal::new(backend) {
        Ok(terminal) => terminal,
        Err(error) => {
            let _ = disable_raw_mode();
            let _ = execute!(
                io::stdout(),
                LeaveAlternateScreen,
                DisableMouseCapture,
                cursor::Show
            );
            return Err(error).context("could not initialize terminal");
        }
    };
    let _ = terminal.clear();

    let mut ui = UiState::new();
    ui.sync_phase(&app);

    let result = event_loop(&mut terminal, &mut app, &mut ui);
    app.shutdown();

    let _ = disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        cursor::Show
    );
    let _ = terminal.show_cursor();

    result?;
    Ok(app)
}

fn install_panic_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            cursor::Show
        );
        previous(info);
    }));
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    ui: &mut UiState,
) -> Result<()> {
    loop {
        app.on_tick();
        if let Ok(size) = terminal.size() {
            ui.wide = layout::is_wide(size.width, size.height);
        }
        ui.sync_phase(app);
        terminal
            .draw(|frame| draw(frame, app, ui))
            .context("could not draw terminal UI")?;

        if app.should_quit {
            break;
        }

        if event::poll(TICK).context("could not poll terminal events")? {
            match event::read().context("could not read terminal event")? {
                Event::Key(key) => {
                    let size = terminal
                        .size()
                        .context("could not read the terminal size")?;
                    let wide = layout::is_wide(size.width, size.height);
                    handle_key(app, ui, key, wide);
                }
                Event::Mouse(mouse) => handle_mouse(app, ui, mouse),
                _ => {}
            }
        }
    }

    Ok(())
}

fn handle_key(app: &mut App, ui: &mut UiState, key: KeyEvent, _wide: bool) {
    if key.kind != KeyEventKind::Press {
        return;
    }

    let ctrl_c = key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl_c {
        app.handle_key(key);
        return;
    }

    let editing = ui.editing.is_some();
    if !editing && key.code == KeyCode::Char('q') {
        app.handle_key(key);
        return;
    }

    if ui.pane == Pane::Settings {
        settings::handle_key(app, ui, key);
        return;
    }

    if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
        ui.toggle_pane();
        settings::start_editing_for_focus(app, ui);
        return;
    }

    if ui.pane == Pane::Folders && app.phase == Phase::Selecting {
        match key.code {
            KeyCode::Char('d') => {
                settings::focus_path(app, ui, PathField::Output);
                return;
            }
            KeyCode::Char('r') => {
                settings::focus_path(app, ui, PathField::Root);
                return;
            }
            _ => {}
        }
    }

    app.handle_key(key);
}

fn handle_mouse(app: &mut App, ui: &mut UiState, mouse: MouseEvent) {
    match mouse.kind {
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
            // The wheel moves the table cursor three rows, which scrolls the
            // view. It never changes pane focus and never commits an input.
            let area = ui.table_area;
            let inside = mouse.column >= area.x
                && mouse.column < area.right()
                && mouse.row >= area.y
                && mouse.row < area.bottom();
            if inside && matches!(app.phase, Phase::Selecting | Phase::Finished) {
                let delta = if mouse.kind == MouseEventKind::ScrollUp {
                    -3
                } else {
                    3
                };
                app.move_cursor_by(delta);
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            let target = ui.clicks.handle_click(mouse.column, mouse.row).copied();

            if let Some(field) = ui.editing {
                let editing_control = match field {
                    PathField::Output => Control::Output,
                    PathField::Root => Control::Root,
                };
                if target == Some(ClickTarget::Control(editing_control)) {
                    return;
                }
                // Clicking away commits first; an invalid path (or a commit
                // that reindexes) keeps focus and consumes the click.
                if !settings::commit_editing(app, ui) {
                    return;
                }
            }

            let Some(target) = target else {
                return;
            };
            match target {
                ClickTarget::FoldersTab => {
                    if ui.pane == Pane::Settings {
                        ui.toggle_pane();
                    }
                }
                ClickTarget::SettingsTab => {
                    if ui.pane == Pane::Folders {
                        ui.toggle_pane();
                        settings::start_editing_for_focus(app, ui);
                    }
                }
                ClickTarget::Row(index) => {
                    ui.pane = Pane::Folders;
                    if matches!(app.phase, Phase::Selecting | Phase::Finished) {
                        app.move_cursor_to(index);
                    }
                }
                ClickTarget::Marker(index) => {
                    ui.pane = Pane::Folders;
                    if app.phase == Phase::Selecting {
                        app.move_cursor_to(index);
                        app.toggle_folder(index);
                    }
                }
                ClickTarget::Control(_) | ClickTarget::Segment(_, _) => {
                    settings::handle_click(app, ui, target);
                }
            }
        }
        _ => {}
    }
}

fn draw(frame: &mut Frame, app: &mut App, ui: &mut UiState) {
    let area = frame.area();
    ui.clicks.clear();
    ui.table_area = Rect::default();
    if area.width < 56 || area.height < 16 {
        let message = Paragraph::new(vec![
            Line::from(Span::styled(
                "Terminal too small",
                Style::new().fg(WARNING).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                format!(
                    "Resize to at least 56 x 16 (now {} x {})",
                    area.width, area.height
                ),
                Style::new().fg(MUTED),
            )),
        ])
        .alignment(Alignment::Center)
        .block(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(BORDER)),
        );
        frame.render_widget(message, area);
        return;
    }

    let plan = layout::plan(area, ui.pane);
    ui.wide = plan.wide;
    match plan.mode {
        layout::Mode::Wide => {
            debug_assert_eq!(plan.content.width, plan.table.width + plan.settings.width);
            debug_assert_eq!(plan.content.height, plan.table.height);
        }
        layout::Mode::NarrowFolders => debug_assert_eq!(plan.table, plan.content),
        layout::Mode::NarrowSettings => debug_assert_eq!(plan.settings, plan.content),
    }

    draw_header(frame, app, ui, plan.header, plan.wide);
    match plan.mode {
        layout::Mode::Wide => {
            draw_table(frame, app, ui, plan.table);
            settings::draw(frame, app, ui, plan.settings);
            draw_status(frame, app, ui, plan.status);
        }
        layout::Mode::NarrowFolders => {
            draw_table(frame, app, ui, plan.table);
            draw_status(frame, app, ui, plan.status);
        }
        layout::Mode::NarrowSettings => {
            settings::draw(frame, app, ui, plan.settings);
        }
    }
    draw_footer(frame, app, ui, plan.footer, plan.wide);
}

fn draw_header(frame: &mut Frame, app: &App, ui: &mut UiState, area: Rect, wide: bool) {
    let format_text = format!(" {} ", app.format.label());
    let mut title_spans = vec![
        Span::styled(
            " ARCHIVER ",
            Style::new()
                .fg(Color::Rgb(8, 47, 45))
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format_text.clone(),
            Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
    ];

    if wide {
        ui.folders_tab = Rect::default();
        ui.settings_tab = Rect::default();
    } else {
        title_spans.push(Span::raw("  "));
        let folders_label = " FOLDERS ";
        let settings_label = " SETTINGS ";
        let tab_style = |active: bool| {
            if active {
                Style::new()
                    .fg(Color::Rgb(8, 47, 45))
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(MUTED).add_modifier(Modifier::BOLD)
            }
        };
        title_spans.push(Span::styled(
            folders_label,
            tab_style(ui.pane == Pane::Folders),
        ));
        title_spans.push(Span::styled(" · ", Style::new().fg(BORDER)));
        title_spans.push(Span::styled(
            settings_label,
            tab_style(ui.pane == Pane::Settings),
        ));

        let mut x = area.x + 1 + " ARCHIVER ".len() as u16 + format_text.len() as u16 + 2;
        let folders_width = folders_label.len() as u16;
        ui.folders_tab = Rect::new(x, area.y, folders_width, 1);
        x += folders_width + 3;
        ui.settings_tab = Rect::new(x, area.y, settings_label.len() as u16, 1);
        ui.clicks.register(ui.folders_tab, ClickTarget::FoldersTab);
        ui.clicks
            .register(ui.settings_tab, ClickTarget::SettingsTab);
    }

    let title = Line::from(title_spans);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(BORDER))
        .title(title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let root = app.root.display().to_string();
    let output = app.output_dir.display().to_string();

    let lines = if inner.height >= 2 {
        vec![
            Line::from(vec![
                Span::styled("ROOT ", Style::new().fg(ACCENT)),
                Span::styled(
                    truncate_middle(&root, inner.width.saturating_sub(5) as usize),
                    Style::new().fg(TEXT),
                ),
            ]),
            Line::from(vec![
                Span::styled("OUT  ", Style::new().fg(ACCENT)),
                Span::styled(
                    truncate_middle(&output, inner.width.saturating_sub(5) as usize),
                    Style::new().fg(TEXT),
                ),
            ]),
        ]
    } else {
        let path = truncate_middle(
            &format!("{root}  →  {output}"),
            inner.width.saturating_sub(5) as usize,
        );
        vec![Line::from(vec![
            Span::styled("DIR  ", Style::new().fg(ACCENT)),
            Span::styled(path, Style::new().fg(TEXT)),
        ])]
    };

    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_table(frame: &mut Frame, app: &mut App, ui: &mut UiState, area: Rect) {
    ui.table_area = area;
    let compact = area.width < 74;
    let scanning = if app.phase == Phase::Indexing {
        app.folders
            .iter()
            .position(|folder| folder.status == Status::Waiting)
    } else {
        None
    };

    let title = table_title(app);
    let border_color = if app.phase == Phase::Finished && app.failed_count() > 0 {
        Color::Rgb(127, 29, 29)
    } else {
        BORDER
    };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(border_color))
        .title(title);

    let header_cells = if compact {
        vec![
            cell_text("", MUTED),
            cell_text("FOLDER", MUTED),
            cell_text("PROGRESS", MUTED),
        ]
    } else {
        vec![
            cell_text("", MUTED),
            cell_text("FOLDER", MUTED),
            cell_text("FILES", MUTED),
            cell_text("SIZE", MUTED),
            cell_text("PROGRESS", MUTED),
        ]
    };
    let header = Row::new(header_cells)
        .style(Style::new().fg(MUTED).add_modifier(Modifier::BOLD))
        .bottom_margin(1);

    let spinner = if app.scan_paused {
        '‖'
    } else {
        app.spinner()
    };
    let rows = app
        .folders
        .iter()
        .enumerate()
        .map(|(index, folder)| {
            let (marker, marker_color) = if folder.scan_error.is_some() {
                ("✕", DANGER)
            } else if folder.selected {
                ("●", SUCCESS)
            } else {
                ("○", MUTED)
            };

            let name_color = match folder.status {
                Status::Running => WARNING,
                Status::Done => TEXT,
                Status::Failed => DANGER,
                Status::Canceled => WARNING,
                Status::Skipped => MUTED,
                Status::Ready | Status::Queued => TEXT,
                Status::Waiting => MUTED,
            };
            let mut name_spans = vec![Span::styled(
                folder.name.clone(),
                Style::new()
                    .fg(name_color)
                    .add_modifier(if folder.status == Status::Running {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            )];
            if !compact && folder.total_warnings() > 0 {
                name_spans.push(Span::styled(
                    format!("  ⚠{}", folder.total_warnings()),
                    Style::new().fg(WARNING),
                ));
            }

            let progress = progress_cell(
                folder,
                app.phase,
                scanning == Some(index),
                app.scan_paused,
                compact,
                spinner,
            );
            if compact {
                Row::new(vec![
                    cell_text(marker, marker_color),
                    Cell::from(Line::from(name_spans)),
                    progress,
                ])
            } else {
                Row::new(vec![
                    cell_text(marker, marker_color),
                    Cell::from(Line::from(name_spans)),
                    right_cell(
                        count_label(folder, app.phase, scanning == Some(index)),
                        MUTED,
                    ),
                    right_cell(
                        size_label(folder, app.phase, scanning == Some(index)),
                        MUTED,
                    ),
                    progress,
                ])
            }
        })
        .collect::<Vec<_>>();

    let widths = if compact {
        vec![
            Constraint::Length(2),
            Constraint::Min(16),
            Constraint::Length(18),
        ]
    } else {
        vec![
            Constraint::Length(2),
            Constraint::Min(18),
            Constraint::Length(7),
            Constraint::Length(10),
            Constraint::Length(24),
        ]
    };

    let highlight = if ui.pane == Pane::Folders {
        Style::new().bg(HIGHLIGHT).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(TEXT)
    };
    let table = Table::new(rows, widths)
        .header(header)
        .block(block)
        .row_highlight_style(highlight)
        .highlight_symbol("▸ ");

    frame.render_stateful_widget(table, area, &mut app.table_state);

    let inner = Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
    );
    for (index, rect) in visible_rows(inner, app.table_state.offset(), app.folders.len()) {
        // The marker is registered before the row: the registry returns the
        // first match, so clicks on the first four columns toggle instead of
        // merely focusing the row.
        let marker = Rect::new(rect.x, rect.y, rect.width.min(4), 1);
        ui.clicks.register(marker, ClickTarget::Marker(index));
        ui.clicks.register(rect, ClickTarget::Row(index));
    }
}

/// Map visible table rows to their screen rectangles.
///
/// The table's inner area starts with the header row plus its one-row bottom
/// margin, then `height` rows starting at the state's scroll offset.
fn visible_rows(inner: Rect, offset: usize, total: usize) -> Vec<(usize, Rect)> {
    let Some(rows_height) = inner.height.checked_sub(2) else {
        return Vec::new();
    };
    (0..rows_height)
        .filter_map(|row| {
            let index = offset + row as usize;
            (index < total)
                .then_some((index, Rect::new(inner.x, inner.y + 2 + row, inner.width, 1)))
        })
        .collect()
}

fn table_title(app: &App) -> Line<'static> {
    let (label, detail) = match app.phase {
        Phase::Indexing => (
            "SCANNING",
            if app.scan_paused {
                format!(
                    "{}/{} indexed · paused",
                    app.scan_position().0,
                    app.folders.len()
                )
            } else {
                format!(
                    "{}/{} indexed · {}",
                    app.scan_position().0,
                    app.folders.len(),
                    app.spinner()
                )
            },
        ),
        Phase::Selecting => (
            "FOLDERS",
            format!(
                "{} of {} selected · {}",
                app.selected_count(),
                app.folders.len(),
                human_bytes(app.selected_bytes())
            ),
        ),
        Phase::Running => (
            "ARCHIVING",
            format!(
                "{}/{} complete · {}",
                app.run_finished_folders(),
                app.run_folder_count,
                app.spinner()
            ),
        ),
        Phase::Finished => {
            let failed = app.failed_count();
            (
                "RESULTS",
                if failed > 0 {
                    format!("{} archived · {} not archived", app.done_count(), failed)
                } else {
                    format!("{} archived", app.done_count())
                },
            )
        }
    };

    Line::from(vec![
        Span::styled(
            format!(" {label} "),
            Style::new()
                .fg(Color::Rgb(8, 47, 45))
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {detail} "), Style::new().fg(MUTED)),
    ])
}

fn progress_cell(
    folder: &Folder,
    phase: Phase,
    is_scanning: bool,
    scan_paused: bool,
    compact: bool,
    spinner: char,
) -> Cell<'static> {
    let bar_width = if compact { 8 } else { 12 };

    match folder.status {
        Status::Waiting => {
            if is_scanning {
                let (label, color) = if scan_paused {
                    ("paused", WARNING)
                } else {
                    ("scanning", INFO)
                };
                line_cell(
                    vec![
                        Span::styled(format!("{spinner} "), Style::new().fg(color)),
                        Span::styled(label, Style::new().fg(color)),
                    ],
                    false,
                )
            } else {
                cell_text("not scanned", MUTED)
            }
        }
        Status::Ready => cell_text("ready", MUTED),
        Status::Queued => cell_text("queued", MUTED),
        Status::Skipped => cell_text("skipped", MUTED),
        Status::Failed => cell_text("✕ failed", DANGER),
        Status::Canceled => cell_text("‖ canceled", WARNING),
        Status::Running => {
            let ratio = folder.ratio();
            let percent = (ratio * 100.0).floor().clamp(0.0, 99.0) as u64;
            let mut spans = bar_spans(ratio, bar_width, INFO);
            spans.push(Span::styled(
                format!(" {percent:>3}%"),
                Style::new().fg(INFO),
            ));
            line_cell(spans, false)
        }
        Status::Done => {
            let warnings = folder.total_warnings();
            let mut spans = if warnings > 0 {
                vec![
                    Span::styled("⚠ ", Style::new().fg(WARNING)),
                    Span::styled("done", Style::new().fg(SUCCESS)),
                ]
            } else {
                vec![
                    Span::styled("✓ ", Style::new().fg(SUCCESS)),
                    Span::styled("done", Style::new().fg(SUCCESS)),
                ]
            };
            if compact {
                spans.push(Span::styled(
                    format!(" {}", human_bytes(folder.output_bytes)),
                    Style::new().fg(MUTED),
                ));
            } else {
                spans.push(Span::styled(
                    format!("  {}", human_bytes(folder.output_bytes)),
                    Style::new().fg(MUTED),
                ));
            }
            line_cell(spans, false)
        }
    }
    .style(
        Style::new().fg(if phase == Phase::Finished && folder.problem().is_some() {
            DANGER
        } else {
            TEXT
        }),
    )
}

fn line_cell(spans: Vec<Span<'static>>, right: bool) -> Cell<'static> {
    let line = Line::from(spans);
    let line = if right {
        line.alignment(Alignment::Right)
    } else {
        line
    };
    Cell::from(line)
}

fn cell_text(text: impl Into<String>, color: Color) -> Cell<'static> {
    Cell::from(Line::from(Span::styled(
        text.into(),
        Style::new().fg(color),
    )))
}

fn right_cell(text: impl Into<String>, color: Color) -> Cell<'static> {
    Cell::from(
        Line::from(Span::styled(text.into(), Style::new().fg(color))).alignment(Alignment::Right),
    )
}

fn draw_status(frame: &mut Frame, app: &App, ui: &UiState, area: Rect) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(BORDER))
        .title(Line::from(Span::styled(
            " STATUS ",
            Style::new().fg(MUTED).add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 {
        return;
    }

    let lines = match app.phase {
        Phase::Indexing => status_indexing(app),
        Phase::Selecting => status_selecting(app, ui.error.as_ref()),
        Phase::Running => status_running(app, inner.width),
        Phase::Finished => status_finished(app, inner.width),
    };

    frame.render_widget(Paragraph::new(lines).style(Style::new().fg(TEXT)), inner);
}

fn status_indexing(app: &App) -> Vec<Line<'static>> {
    let (indexed, total) = app.scan_position();
    let (files, bytes) = app.scan_totals();
    let current = app
        .folders
        .iter()
        .find(|folder| folder.status == Status::Waiting);

    let marker = if app.scan_paused {
        "‖".to_owned()
    } else {
        app.spinner().to_string()
    };
    let headline = if app.scan_paused {
        format!(
            "Scan paused at folder {}/{}",
            (indexed + 1).min(total),
            total
        )
    } else {
        format!("Indexing folder {}/{}", (indexed + 1).min(total), total)
    };
    let headline_color = if app.scan_paused { WARNING } else { TEXT };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{marker} "),
                Style::new().fg(if app.scan_paused { WARNING } else { INFO }),
            ),
            Span::styled(
                headline,
                Style::new().fg(headline_color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ·  {} · {} so far", file_count(files), human_bytes(bytes)),
                Style::new().fg(MUTED),
            ),
        ]),
        match current {
            Some(folder) => Line::from(vec![
                Span::styled("↳ ", Style::new().fg(MUTED)),
                Span::styled(folder.name.clone(), Style::new().fg(INFO)),
                Span::styled(
                    format!(
                        "  ·  {} · {}",
                        file_count(folder.files),
                        human_bytes(folder.bytes)
                    ),
                    Style::new().fg(MUTED),
                ),
            ]),
            None => Line::from(Span::styled(
                "Finishing the folder index…",
                Style::new().fg(MUTED),
            )),
        },
        Line::from(Span::styled(
            if app.scan_paused {
                "Sizes already found are kept · p or space resumes · esc stops scanning".to_owned()
            } else if app.scan_interrupted {
                "Stopping the scan · folders indexed so far are kept".to_owned()
            } else {
                "Sizes are scanned first so byte progress and ETAs stay accurate.".to_owned()
            },
            Style::new().fg(MUTED),
        )),
    ];

    let warnings: usize = app.folders.iter().map(Folder::total_warnings).sum();
    if warnings > 0 {
        lines[2] = Line::from(Span::styled(
            format!("⚠ {warnings} unreadable entries skipped while indexing"),
            Style::new().fg(WARNING),
        ));
    } else if let Some(notice) = &app.notice {
        lines[2] = Line::from(Span::styled(notice.clone(), Style::new().fg(WARNING)));
    }

    lines
}

fn status_selecting(app: &App, error: Option<&state::PathError>) -> Vec<Line<'static>> {
    let mut lines = Vec::with_capacity(3);
    lines.push(Line::from(vec![
        Span::styled("SELECTED ", Style::new().fg(ACCENT)),
        Span::styled(
            format!("{} of {} folders", app.selected_count(), app.folders.len()),
            Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  ·  {}", human_bytes(app.selected_bytes())),
            Style::new().fg(MUTED),
        ),
        Span::styled(
            format!("  ·  {} archives", app.format.label()),
            Style::new().fg(MUTED),
        ),
    ]));

    lines.push(match app.focused() {
        Some(folder) if folder.scan_error.is_some() => Line::from(vec![
            Span::styled("✕ ", Style::new().fg(DANGER)),
            Span::styled(
                format!(
                    "{}: {}",
                    folder.name,
                    folder.problem().unwrap_or("indexing failed")
                ),
                Style::new().fg(DANGER),
            ),
        ]),
        Some(folder) if folder.status == Status::Waiting => Line::from(vec![
            Span::styled("◌ ", Style::new().fg(MUTED)),
            Span::styled(
                folder.name.clone(),
                Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "  ·  not scanned yet — press s to resume the scan",
                Style::new().fg(MUTED),
            ),
        ]),
        Some(folder) => {
            let preview = app.output_name_preview(folder);
            let mut spans = vec![
                Span::styled("↳ ", Style::new().fg(ACCENT)),
                Span::styled(
                    folder.name.clone(),
                    Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(
                        "  ·  {}  ·  {}  ·  {}",
                        file_count(folder.files),
                        human_bytes(folder.bytes),
                        file_name(&preview)
                    ),
                    Style::new().fg(MUTED),
                ),
            ];
            if folder.total_warnings() > 0 {
                spans.push(Span::styled(
                    format!("  ·  ⚠{}", folder.total_warnings()),
                    Style::new().fg(WARNING),
                ));
            }
            Line::from(spans)
        }
        None => Line::from(Span::styled("No folder selected.", Style::new().fg(MUTED))),
    });

    lines.push(if let Some(error) = error {
        Line::from(vec![
            Span::styled("✕ ", Style::new().fg(DANGER)),
            Span::styled(
                format!("{}: {}", error.field.label(), error.message),
                Style::new().fg(DANGER),
            ),
        ])
    } else if let Some(notice) = &app.notice {
        Line::from(Span::styled(notice.clone(), Style::new().fg(WARNING)))
    } else {
        Line::from(vec![
            Span::styled(
                format!(
                    "{} · {} · {} · {}",
                    app.format.label(),
                    compression_label(app),
                    if app.include_root {
                        "root folder kept"
                    } else {
                        "contents only"
                    },
                    if app.overwrite {
                        "replace existing"
                    } else {
                        "new name if exists"
                    }
                ),
                Style::new().fg(MUTED),
            ),
            Span::styled(
                "     space toggle · d output · r root · enter archive",
                Style::new().fg(Color::Rgb(82, 82, 91)),
            ),
        ])
    });

    lines
}

fn status_running(app: &App, width: u16) -> Vec<Line<'static>> {
    let mut lines = Vec::with_capacity(3);

    lines.push(match app.active_running_folder() {
        Some(folder) => {
            let speed = folder
                .started_at
                .map(|started| {
                    let elapsed = started.elapsed().as_secs_f64().max(0.05);
                    folder.done_bytes as f64 / elapsed
                })
                .unwrap_or(0.0);
            let eta = if speed >= 1.0 {
                Some(Duration::from_secs_f64(
                    folder.bytes.saturating_sub(folder.done_bytes) as f64 / speed,
                ))
            } else {
                None
            };
            meter_line(
                &folder.name,
                folder.ratio(),
                folder.done_bytes,
                folder.bytes,
                speed,
                eta,
                width,
                INFO,
                false,
            )
        }
        None => line_message(app.spinner(), "Starting next folder…", INFO),
    });

    lines.push(meter_line(
        "all",
        app.overall_ratio(),
        app.run_processed_bytes(),
        app.run_total_bytes,
        app.throughput(),
        app.eta(),
        width,
        ACCENT,
        false,
    ));

    lines.push(if app.cancel_requested {
        Line::from(Span::styled(
            app.notice
                .clone()
                .unwrap_or_else(|| "Cancelling…".to_owned()),
            Style::new().fg(WARNING),
        ))
    } else if let Some(folder) = app.active_running_folder() {
        if let Some(file) = &folder.current_file {
            Line::from(vec![
                Span::styled("↳ ", Style::new().fg(MUTED)),
                Span::styled(
                    truncate_left(file, width.saturating_sub(4).max(10) as usize),
                    Style::new().fg(MUTED),
                ),
            ])
        } else {
            Line::from(Span::styled(
                "Waiting for the first file…",
                Style::new().fg(MUTED),
            ))
        }
    } else {
        Line::from(Span::styled(
            "Packaging the current folder…",
            Style::new().fg(MUTED),
        ))
    });

    lines
}

fn status_finished(app: &App, width: u16) -> Vec<Line<'static>> {
    let done = app.done_count();
    let failed = app.failed_count();
    let mut summary = vec![
        Span::styled("✓ ", Style::new().fg(SUCCESS).add_modifier(Modifier::BOLD)),
        Span::styled(
            format!("{done} archived"),
            Style::new().fg(SUCCESS).add_modifier(Modifier::BOLD),
        ),
    ];
    if failed > 0 {
        summary.push(Span::styled("  ·  ", Style::new().fg(MUTED)));
        summary.push(Span::styled(
            format!("{failed} not archived"),
            Style::new().fg(DANGER),
        ));
    }
    summary.push(Span::styled("  ·  ", Style::new().fg(MUTED)));
    summary.push(Span::styled(
        format!(
            "{} in {}",
            human_bytes(app.run_processed_bytes()),
            format_duration(app.run_elapsed())
        ),
        Style::new().fg(MUTED),
    ));

    let mut lines = vec![Line::from(summary)];

    lines.push(match app.focused() {
        Some(folder) => match folder.status {
            Status::Done => {
                let path = folder
                    .output
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| app.output_name_preview(folder));
                let suffix = format!(
                    "  ·  {} in {}",
                    human_bytes(folder.output_bytes),
                    format_duration(folder.duration.unwrap_or_default())
                );
                let path_width = (width as usize).saturating_sub(suffix.chars().count() + 3);
                Line::from(vec![
                    Span::styled("↳ ", Style::new().fg(SUCCESS)),
                    Span::styled(
                        truncate_middle(&path, path_width.max(8)),
                        Style::new().fg(MUTED),
                    ),
                    Span::styled(suffix, Style::new().fg(MUTED)),
                ])
            }
            Status::Failed => Line::from(vec![
                Span::styled("✕ ", Style::new().fg(DANGER)),
                Span::styled(
                    truncate_middle(
                        folder
                            .problem()
                            .unwrap_or("Archive failed without an error message."),
                        width.saturating_sub(4) as usize,
                    ),
                    Style::new().fg(DANGER),
                ),
            ]),
            Status::Canceled => Line::from(vec![
                Span::styled("‖ ", Style::new().fg(WARNING)),
                Span::styled(
                    format!("{} was canceled", folder.name),
                    Style::new().fg(WARNING),
                ),
            ]),
            _ => Line::from(Span::styled(
                format!("{} was not archived.", folder.name),
                Style::new().fg(MUTED),
            )),
        },
        None => Line::from(Span::styled("No folders.", Style::new().fg(MUTED))),
    });

    lines.push(if let Some(notice) = &app.notice {
        Line::from(Span::styled(notice.clone(), Style::new().fg(WARNING)))
    } else if let Some(folder) = app.focused()
        && let Some(warning) = folder.warning_text()
    {
        Line::from(vec![
            Span::styled("⚠ ", Style::new().fg(WARNING)),
            Span::styled(truncate_middle(warning, 110), Style::new().fg(WARNING)),
        ])
    } else {
        Line::from(Span::styled(
            "enter chooses folders again · q exits",
            Style::new().fg(MUTED),
        ))
    });

    lines
}

#[allow(clippy::too_many_arguments)]
fn meter_line(
    label: &str,
    ratio: f64,
    done: u64,
    total: u64,
    speed: f64,
    eta: Option<Duration>,
    width: u16,
    color: Color,
    complete: bool,
) -> Line<'static> {
    let percent = if complete {
        (ratio * 100.0).round().clamp(0.0, 100.0) as u64
    } else {
        (ratio * 100.0).floor().clamp(0.0, 99.0) as u64
    };
    let sizes = format!("{} / {}", human_bytes(done), human_bytes(total));
    let speed = format!("{}/s", human_bytes(speed.max(0.0) as u64));
    let mut suffixes = vec![
        format!(" {percent:>3}%  {sizes}  {speed}"),
        format!(" {percent:>3}%  {sizes}"),
        format!(" {percent:>3}%"),
    ];
    if let Some(eta) = eta {
        suffixes.insert(
            0,
            format!(
                " {percent:>3}%  {sizes}  {speed}  ETA {}",
                format_duration_short(eta)
            ),
        );
    }

    let label_width = 14.min(width as usize / 4).max(8);
    let label = truncate_end(label, label_width);
    let suffix = suffixes
        .into_iter()
        .find(|suffix| label_width + 1 + 4 + suffix.chars().count() <= width as usize)
        .unwrap_or_else(|| format!(" {percent:>3}%"));
    let bar_width = (width as usize)
        .saturating_sub(label_width + 1 + suffix.chars().count())
        .clamp(4, 40);
    let mut spans = vec![
        Span::styled(
            format!("{label:<label_width$}"),
            Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ];
    spans.extend(bar_spans(ratio, bar_width, color));
    spans.push(Span::styled(suffix, Style::new().fg(MUTED)));

    Line::from(spans)
}

fn bar_spans(ratio: f64, width: usize, color: Color) -> Vec<Span<'static>> {
    let filled = ((ratio.clamp(0.0, 1.0)) * width as f64).round() as usize;
    let filled = filled.min(width);
    let mut spans = Vec::new();
    if filled > 0 {
        spans.push(Span::styled("█".repeat(filled), Style::new().fg(color)));
    }
    if filled < width {
        spans.push(Span::styled(
            "░".repeat(width - filled),
            Style::new().fg(EMPTY_BAR),
        ));
    }
    spans
}

fn draw_footer(frame: &mut Frame, app: &App, ui: &UiState, area: Rect, wide: bool) {
    let lines = if ui.pane == Pane::Settings {
        settings_footer(app, ui, area, wide)
    } else {
        match app.phase {
            Phase::Indexing => {
                let hints = vec![
                    ("p", if app.scan_paused { "resume" } else { "pause" }),
                    ("esc", "stop scan"),
                    ("q", "quit"),
                    ("tab", "settings"),
                ];
                vec![
                    hint_line(&hints),
                    Line::from(Span::styled(
                        if app.scan_paused {
                            "Scan paused — sizes found so far are kept"
                        } else if app.scan_interrupted {
                            "Stopping the scan…"
                        } else {
                            "Building the folder index…"
                        },
                        Style::new().fg(MUTED),
                    )),
                ]
            }
            Phase::Selecting if area.width < 90 => {
                let mut second = vec![
                    ("f", "format"),
                    ("c", "level"),
                    ("enter", "archive"),
                    ("q", "quit"),
                ];
                if app.has_unscanned() {
                    second.insert(2, ("s", "resume scan"));
                }
                vec![
                    hint_line(&[
                        ("space", "toggle"),
                        ("a/n", "all/none"),
                        ("d", "output"),
                        ("r", "root"),
                    ]),
                    hint_line(&second),
                ]
            }
            Phase::Selecting => {
                let mut second = vec![
                    ("f", "format"),
                    ("c", "compression"),
                    ("b", "root"),
                    ("o", "overwrite"),
                    ("enter", "archive"),
                    ("q", "quit"),
                ];
                if app.has_unscanned() {
                    second.insert(4, ("s", "resume scan"));
                }
                let mut first = vec![
                    ("space", "toggle"),
                    ("a", "all"),
                    ("n", "none"),
                    ("d", "output"),
                    ("r", "root"),
                    ("↑↓", "move"),
                ];
                if wide {
                    first.push(("tab", "settings"));
                }
                vec![hint_line(&first), hint_line(&second)]
            }
            Phase::Running => {
                let path = app.output_dir.display().to_string();
                let path_width = (area.width as usize).saturating_sub("Writing to ".len() + 1);
                let hints = vec![
                    ("esc", if wide { "cancel current" } else { "cancel" }),
                    ("q", "cancel & quit"),
                    ("tab", "settings"),
                ];
                vec![
                    hint_line(&hints),
                    Line::from(Span::styled(
                        format!("Writing to {}", truncate_middle(&path, path_width)),
                        Style::new().fg(MUTED),
                    )),
                ]
            }
            Phase::Finished => {
                let summary = if area.width < 90 {
                    format!("{} archived", app.done_count())
                } else {
                    format!(
                        "{} archived to {}",
                        app.done_count(),
                        truncate_middle(&app.output_dir.display().to_string(), 80)
                    )
                };
                let hints = if wide {
                    vec![
                        ("↑↓", "inspect"),
                        ("enter", "select again"),
                        ("q", "quit"),
                        ("tab", "settings"),
                    ]
                } else {
                    vec![
                        ("enter", "select again"),
                        ("tab", "settings"),
                        ("q", "quit"),
                    ]
                };
                vec![
                    hint_line(&hints),
                    Line::from(Span::styled(summary, Style::new().fg(MUTED))),
                ]
            }
        }
    };

    // No wrapping: each line is truncated at the area width so the footer
    // always stays within its two rows, even at 56 columns.
    frame.render_widget(Paragraph::new(lines).style(Style::new().fg(MUTED)), area);
}

fn settings_footer(app: &App, ui: &UiState, area: Rect, wide: bool) -> Vec<Line<'static>> {
    if !wide {
        let first = match app.phase {
            Phase::Indexing => "↑↓ control · enter pause/resume · esc stop · q quit",
            Phase::Selecting => "↑↓ control · ←→ value · enter activate · esc folders",
            Phase::Running => "enter cancel · esc cancel · q cancel & quit",
            Phase::Finished => "enter archive again · esc folders · q quit",
        };
        // The status panel is hidden on this tab, so its last line carries
        // path errors and notices instead.
        let second = if let Some(error) = &ui.error {
            Line::from(Span::styled(
                truncate_end(
                    &format!("✕ {}: {}", error.field.label(), error.message),
                    area.width as usize,
                ),
                Style::new().fg(DANGER),
            ))
        } else if let Some(notice) = &app.notice {
            Line::from(Span::styled(
                truncate_end(notice, area.width as usize),
                Style::new().fg(WARNING),
            ))
        } else {
            let text = match app.phase {
                Phase::Indexing => {
                    "Settings are read-only while the folder index is built.".to_owned()
                }
                Phase::Selecting => "tab also returns to the folder table.".to_owned(),
                Phase::Running => {
                    let path = app.output_dir.display().to_string();
                    let path_width = (area.width as usize).saturating_sub("Writing to ".len() + 1);
                    format!("Writing to {}", truncate_middle(&path, path_width))
                }
                Phase::Finished => format!("{} archived", app.done_count()),
            };
            Line::from(Span::styled(text, Style::new().fg(MUTED)))
        };
        return vec![
            Line::from(Span::styled(
                truncate_end(first, area.width as usize),
                Style::new().fg(MUTED),
            )),
            second,
        ];
    }

    match app.phase {
        Phase::Indexing => vec![
            hint_line(&[
                ("↑↓", "control"),
                ("enter", "activate"),
                ("esc", "stop scan"),
                ("q", "quit"),
            ]),
            Line::from(Span::styled(
                "Settings are read-only while the folder index is built.",
                Style::new().fg(MUTED),
            )),
        ],
        Phase::Selecting => vec![
            hint_line(&[
                ("↑↓", "control"),
                ("←→", "value"),
                ("enter", "activate"),
                ("esc", "folders"),
                ("q", "quit"),
            ]),
            Line::from(Span::styled(
                "tab also returns to the folder table.",
                Style::new().fg(MUTED),
            )),
        ],
        Phase::Running => {
            let path = app.output_dir.display().to_string();
            let path_width = (area.width as usize).saturating_sub("Writing to ".len() + 1);
            vec![
                hint_line(&[
                    ("enter", "cancel"),
                    ("esc", "cancel"),
                    ("q", "cancel & quit"),
                ]),
                Line::from(Span::styled(
                    format!("Writing to {}", truncate_middle(&path, path_width)),
                    Style::new().fg(MUTED),
                )),
            ]
        }
        Phase::Finished => vec![
            hint_line(&[
                ("enter", "archive again"),
                ("esc", "folders"),
                ("q", "quit"),
            ]),
            Line::from(Span::styled(
                format!("{} archived", app.done_count()),
                Style::new().fg(MUTED),
            )),
        ],
    }
}

fn hint_line(hints: &[(&str, &str)]) -> Line<'static> {
    let mut spans = Vec::new();
    for (index, (key, label)) in hints.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled("   ", Style::new().fg(BORDER)));
        }
        spans.push(Span::styled(
            format!(" {key} "),
            Style::new()
                .fg(ACCENT)
                .bg(Color::Rgb(24, 24, 27))
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(format!(" {label}"), Style::new().fg(MUTED)));
    }
    Line::from(spans)
}

fn count_label(folder: &Folder, phase: Phase, is_scanning: bool) -> String {
    if phase == Phase::Indexing && folder.status == Status::Waiting && !is_scanning {
        "…".to_owned()
    } else {
        thousands(folder.files)
    }
}

fn size_label(folder: &Folder, phase: Phase, is_scanning: bool) -> String {
    if phase == Phase::Indexing && folder.status == Status::Waiting && !is_scanning {
        "…".to_owned()
    } else {
        human_bytes(folder.bytes)
    }
}

fn compression_label(app: &App) -> &'static str {
    match app.format {
        ArchiveFormat::Zip => app.compression.label(),
        ArchiveFormat::TarGz => "gzip",
    }
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

fn line_message(marker: impl Into<String>, message: &str, color: Color) -> Line<'static> {
    let marker = marker.into();
    Line::from(vec![
        Span::styled(format!("{marker} "), Style::new().fg(color)),
        Span::styled(message.to_owned(), Style::new().fg(color)),
    ])
}

pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    if unit == 0 {
        format!("{bytes} B")
    } else if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else if value >= 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

fn file_count(files: u64) -> String {
    format!(
        "{} file{}",
        thousands(files),
        if files == 1 { "" } else { "s" }
    )
}

pub fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut output = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            output.push(',');
        }
        output.push(character);
    }
    output
}

pub fn format_duration(duration: Duration) -> String {
    if duration < Duration::from_secs(1) {
        return "<1s".to_owned();
    }
    let seconds = duration.as_secs();
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    let seconds = seconds % 60;
    if minutes < 60 {
        return format!("{minutes}m {seconds:02}s");
    }
    let hours = minutes / 60;
    let minutes = minutes % 60;
    format!("{hours}h {minutes:02}m")
}

pub fn format_duration_short(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds < 60 {
        return format!("{}s", seconds.max(1));
    }
    if seconds < 3600 {
        return format!("{}m", seconds / 60);
    }
    format!("{}h", seconds / 3600)
}

fn truncate_end(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut output = text.chars().take(max.saturating_sub(1)).collect::<String>();
    output.push('…');
    output
}

fn truncate_middle(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max || max < 5 {
        return truncate_end(text, max);
    }
    let keep_left = (max - 1) / 2;
    let keep_right = max - 1 - keep_left;
    let left = text.chars().take(keep_left).collect::<String>();
    let right = text
        .chars()
        .rev()
        .take(keep_right)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    format!("{left}…{right}")
}

fn truncate_left(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let tail = text
        .chars()
        .rev()
        .take(max.saturating_sub(1))
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::PathBuf;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use tempfile::TempDir;

    use crate::app::Settings;
    use crate::archive::Compression;
    use crate::ui::state::{ClickTarget, Control, PathField};

    #[test]
    fn formats_human_sizes() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1024), "1.00 KiB");
        assert_eq!(human_bytes(10 * 1024 * 1024), "10.0 MiB");
        assert_eq!(human_bytes(150 * 1024 * 1024 * 1024), "150 GiB");
    }

    #[test]
    fn formats_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(12_345_678), "12,345,678");
    }

    #[test]
    fn truncation_stays_within_limit() {
        assert_eq!(truncate_end("abcdef", 4), "abc…");
        assert_eq!(truncate_middle("abcdefghij", 5), "ab…ij");
        assert_eq!(truncate_left("abcdefghij", 5), "…ghij");
    }

    fn app_in(phase: Phase) -> App {
        let mut app = App::new(
            PathBuf::from("/tmp/archive-compresser-ui-test-root"),
            PathBuf::from("/tmp/archive-compresser-ui-test-root/archives"),
            Vec::new(),
            Settings {
                format: ArchiveFormat::Zip,
                compression: Compression::Deflate,
                overwrite: false,
                include_root: true,
            },
        )
        .unwrap();
        app.shutdown();
        app.phase = phase;
        app
    }

    fn render_screen(app: &mut App, ui: &mut UiState, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| draw(frame, app, ui))
            .expect("draw should succeed");
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn wide_layout_draws_the_table_and_all_settings() {
        let mut app = app_in(Phase::Selecting);
        let mut ui = UiState::new();
        ui.sync_phase(&app);

        let screen = render_screen(&mut app, &mut ui, 90, 20);

        for needle in [
            "FOLDERS",
            "SETTINGS",
            "Format",
            "Compress",
            "Keep folder name",
            "Overwrite existing",
            "OUT",
            "ROOT",
            "Start archiving",
        ] {
            assert!(screen.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn keyboard_can_operate_the_settings_pane() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("root");
        std::fs::create_dir_all(root.join("alpha")).unwrap();
        let output = temp.path().join("archives");
        let mut app = App::new(
            root.clone(),
            output,
            vec![root.join("alpha")],
            Settings {
                format: ArchiveFormat::Zip,
                compression: Compression::Deflate,
                overwrite: false,
                include_root: true,
            },
        )
        .unwrap();
        app.shutdown();
        app.phase = Phase::Selecting;
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);

        handle_key(&mut app, &mut ui, key(KeyCode::Tab), true);
        assert_eq!(ui.pane, Pane::Settings);
        assert_eq!(ui.focus.current(), Some(&Control::Format));

        handle_key(&mut app, &mut ui, key(KeyCode::Right), true);
        assert_eq!(app.format, ArchiveFormat::TarGz);

        handle_key(&mut app, &mut ui, key(KeyCode::Down), true);
        assert_eq!(ui.focus.current(), Some(&Control::Compression));
        handle_key(&mut app, &mut ui, key(KeyCode::Enter), true);
        assert_eq!(app.compression, Compression::Deflate);

        handle_key(&mut app, &mut ui, key(KeyCode::Down), true);
        assert_eq!(ui.focus.current(), Some(&Control::KeepRoot));
        handle_key(&mut app, &mut ui, key(KeyCode::Enter), true);
        assert!(!app.include_root);

        handle_key(&mut app, &mut ui, key(KeyCode::Down), true);
        assert_eq!(ui.focus.current(), Some(&Control::Overwrite));
        handle_key(&mut app, &mut ui, key(KeyCode::Enter), true);
        assert!(app.overwrite);

        handle_key(&mut app, &mut ui, key(KeyCode::Down), true);
        assert_eq!(ui.focus.current(), Some(&Control::Output));
        assert_eq!(ui.editing, Some(PathField::Output));

        handle_key(&mut app, &mut ui, key(KeyCode::Down), true);
        assert_eq!(ui.focus.current(), Some(&Control::Root));
        assert_eq!(ui.editing, Some(PathField::Root));

        handle_key(&mut app, &mut ui, key(KeyCode::Down), true);
        assert_eq!(ui.focus.current(), Some(&Control::PrimaryAction));
        assert_eq!(ui.editing, None);
        handle_key(&mut app, &mut ui, key(KeyCode::Enter), true);
        assert_eq!(app.phase, Phase::Selecting);
        assert!(app.notice.is_some());

        handle_key(&mut app, &mut ui, key(KeyCode::Esc), true);
        assert_eq!(ui.pane, Pane::Folders);
    }

    #[test]
    fn d_and_r_focus_the_path_inputs() {
        let (_temp, mut app) = {
            let temp = TempDir::new().unwrap();
            let root = temp.path().join("root");
            std::fs::create_dir_all(root.join("alpha")).unwrap();
            let mut app = App::new(
                root.clone(),
                temp.path().join("archives"),
                vec![root.join("alpha")],
                Settings {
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
        };
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);

        handle_key(&mut app, &mut ui, key(KeyCode::Char('d')), true);
        assert_eq!(ui.pane, Pane::Settings);
        assert_eq!(ui.focus.current(), Some(&Control::Output));
        assert_eq!(ui.editing, Some(PathField::Output));

        handle_key(&mut app, &mut ui, key(KeyCode::Esc), true);
        handle_key(&mut app, &mut ui, key(KeyCode::Tab), true);
        handle_key(&mut app, &mut ui, key(KeyCode::Char('r')), true);
        assert_eq!(ui.focus.current(), Some(&Control::Root));
        assert_eq!(ui.editing, Some(PathField::Root));
    }

    #[test]
    fn finished_wide_layout_offers_archive_again() {
        let mut app = app_in(Phase::Finished);
        let mut ui = UiState::new();
        ui.sync_phase(&app);

        let screen = render_screen(&mut app, &mut ui, 90, 20);

        assert!(screen.contains("RESULTS"));
        assert!(screen.contains("Archive again"));
    }

    #[test]
    fn narrow_layouts_show_the_tabs_without_the_rail() {
        for (width, height) in [(89, 24), (90, 19)] {
            let mut app = app_in(Phase::Selecting);
            let mut ui = UiState::new();
            ui.sync_phase(&app);

            let screen = render_screen(&mut app, &mut ui, width, height);

            assert!(screen.contains("FOLDERS"));
            assert!(screen.contains("SETTINGS"));
            assert!(!screen.contains("Keep folder name"));
        }
    }

    #[test]
    fn narrow_folders_tab_at_the_minimum_size() {
        let mut app = app_in(Phase::Selecting);
        let mut ui = UiState::new();
        ui.sync_phase(&app);

        let screen = render_screen(&mut app, &mut ui, 56, 16);

        assert!(screen.contains("FOLDERS"));
        assert!(screen.contains("SETTINGS"));
        assert!(screen.contains("FOLDER"));
        assert!(screen.contains("STATUS"));
    }

    #[test]
    fn narrow_settings_tab_at_the_minimum_size() {
        let mut app = app_in(Phase::Selecting);
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        ui.pane = Pane::Settings;
        ui.error = Some(crate::ui::state::PathError {
            field: PathField::Output,
            message: "could not create /nope".to_owned(),
        });

        let screen = render_screen(&mut app, &mut ui, 56, 16);

        for needle in [
            "Format",
            "Compress",
            "Keep folder name",
            "Overwrite existing",
            "OUT",
            "ROOT",
            "Start archiving",
            "could not create /nope",
        ] {
            assert!(screen.contains(needle), "missing {needle}");
        }
        assert!(!screen.contains(" STATUS "));
        assert!(ui.folders_tab.width > 0);
        assert!(ui.settings_tab.width > 0);
        assert!(ui.settings_tab.x > ui.folders_tab.x);
    }

    #[test]
    fn tab_switches_the_narrow_tabs() {
        let mut app = app_in(Phase::Selecting);
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);

        handle_key(&mut app, &mut ui, key(KeyCode::Tab), false);
        assert_eq!(ui.pane, Pane::Settings);

        handle_key(&mut app, &mut ui, key(KeyCode::Tab), false);
        assert_eq!(ui.pane, Pane::Folders);
    }

    fn mouse_app() -> (TempDir, App) {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("root");
        let mut paths = Vec::new();
        for name in ["alpha", "beta", "delta", "epsilon", "gamma"] {
            let path = root.join(name);
            std::fs::create_dir_all(&path).unwrap();
            paths.push(path);
        }
        let mut app = App::new(
            root.clone(),
            temp.path().join("archives"),
            paths,
            Settings {
                format: ArchiveFormat::Zip,
                compression: Compression::Deflate,
                overwrite: false,
                include_root: true,
            },
        )
        .unwrap();
        app.shutdown();
        app.phase = Phase::Selecting;
        for folder in &mut app.folders {
            folder.status = Status::Ready;
            folder.selected = true;
        }
        (temp, app)
    }

    fn region_center(ui: &UiState, target: ClickTarget) -> (u16, u16) {
        let area = ui
            .clicks
            .regions()
            .iter()
            .find(|region| region.data == target)
            .unwrap_or_else(|| panic!("no region for {target:?}"))
            .area;
        (area.x + area.width / 2, area.y)
    }

    fn click(app: &mut App, ui: &mut UiState, column: u16, row: u16) {
        handle_mouse(
            app,
            ui,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            },
        );
    }

    #[test]
    fn visible_rows_follow_the_offset() {
        let inner = Rect::new(1, 1, 50, 4);

        let rows = visible_rows(inner, 0, 5);
        assert_eq!(
            rows.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(rows[0].1, Rect::new(1, 3, 50, 1));

        let rows = visible_rows(inner, 3, 5);
        assert_eq!(
            rows.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            [3, 4]
        );

        let rows = visible_rows(inner, 4, 5);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, 4);
    }

    #[test]
    fn marker_click_toggles_instead_of_only_focusing_the_row() {
        let (_temp, mut app) = mouse_app();
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        render_screen(&mut app, &mut ui, 90, 20);

        let (x, y) = region_center(&ui, ClickTarget::Marker(1));
        click(&mut app, &mut ui, x, y);

        assert!(!app.folders[1].selected);
        assert_eq!(app.cursor, 1);
        assert_eq!(ui.pane, Pane::Folders);
    }

    #[test]
    fn row_click_moves_the_cursor_and_focuses_the_table() {
        let (_temp, mut app) = mouse_app();
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        render_screen(&mut app, &mut ui, 90, 20);
        ui.pane = Pane::Settings;

        let (x, y) = region_center(&ui, ClickTarget::Row(2));
        click(&mut app, &mut ui, x + 10, y);

        assert_eq!(app.cursor, 2);
        assert_eq!(ui.pane, Pane::Folders);
        assert!(app.folders[2].selected);
    }

    #[test]
    fn segment_click_chooses_the_clicked_option() {
        let (_temp, mut app) = mouse_app();
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        render_screen(&mut app, &mut ui, 90, 20);

        let (x, y) = region_center(&ui, ClickTarget::Segment(Control::Format, true));
        click(&mut app, &mut ui, x, y);

        assert_eq!(app.format, ArchiveFormat::TarGz);
        assert_eq!(ui.pane, Pane::Settings);
        assert_eq!(ui.focus.current(), Some(&Control::Format));
    }

    #[test]
    fn checkbox_click_toggles_it() {
        let (_temp, mut app) = mouse_app();
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        render_screen(&mut app, &mut ui, 90, 20);

        let (x, y) = region_center(&ui, ClickTarget::Control(Control::KeepRoot));
        click(&mut app, &mut ui, x, y);

        assert!(!app.include_root);
    }

    #[test]
    fn narrow_tab_clicks_switch_the_tab() {
        let (_temp, mut app) = mouse_app();
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        render_screen(&mut app, &mut ui, 56, 16);

        let (x, y) = region_center(&ui, ClickTarget::SettingsTab);
        click(&mut app, &mut ui, x, y);
        assert_eq!(ui.pane, Pane::Settings);

        render_screen(&mut app, &mut ui, 56, 16);
        let (x, y) = region_center(&ui, ClickTarget::FoldersTab);
        click(&mut app, &mut ui, x, y);
        assert_eq!(ui.pane, Pane::Folders);
    }

    #[test]
    fn clicking_away_commits_a_valid_path_first() {
        let (temp, mut app) = mouse_app();
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        render_screen(&mut app, &mut ui, 90, 20);
        let (x, y) = region_center(&ui, ClickTarget::Control(Control::Overwrite));

        ui.pane = Pane::Settings;
        ui.focus_control(Control::Output);
        ui.start_editing(&app, PathField::Output);
        let target = temp.path().join("elsewhere");
        std::fs::create_dir_all(&target).unwrap();
        ui.input_mut(PathField::Output)
            .set_text(target.display().to_string());

        click(&mut app, &mut ui, x, y);

        assert_eq!(ui.editing, None);
        assert_eq!(app.output_dir, std::fs::canonicalize(&target).unwrap());
        assert!(app.overwrite);
    }

    #[test]
    fn an_invalid_path_consumes_the_click() {
        let (_temp, mut app) = mouse_app();
        let output = app.output_dir.clone();
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        render_screen(&mut app, &mut ui, 90, 20);
        let (x, y) = region_center(&ui, ClickTarget::Control(Control::Overwrite));

        ui.pane = Pane::Settings;
        ui.focus_control(Control::Output);
        ui.start_editing(&app, PathField::Output);
        ui.input_mut(PathField::Output).clear();

        click(&mut app, &mut ui, x, y);

        assert_eq!(ui.editing, Some(PathField::Output));
        assert!(ui.error.is_some());
        assert!(!app.overwrite);
        assert_eq!(app.output_dir, output);
    }

    #[test]
    fn wheel_over_the_table_moves_the_cursor_without_committing() {
        let (_temp, mut app) = mouse_app();
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        render_screen(&mut app, &mut ui, 90, 20);
        ui.pane = Pane::Settings;
        ui.focus_control(Control::Output);
        ui.start_editing(&app, PathField::Output);

        let (column, row) = (ui.table_area.x + 5, ui.table_area.y + 2);
        handle_mouse(
            &mut app,
            &mut ui,
            MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            },
        );

        assert_eq!(app.cursor, 3);
        assert_eq!(ui.pane, Pane::Settings);
        assert_eq!(ui.editing, Some(PathField::Output));
    }

    #[test]
    fn d_focuses_the_output_input_in_narrow_mode() {
        let mut app = app_in(Phase::Selecting);
        let mut ui = UiState::new();
        ui.sync_phase(&app);
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);

        handle_key(&mut app, &mut ui, key(KeyCode::Char('d')), false);

        assert_eq!(ui.pane, Pane::Settings);
        assert_eq!(ui.focus.current(), Some(&Control::Output));
        assert_eq!(ui.editing, Some(PathField::Output));
    }
}
