//! Pure layout planner for the wide and narrow interfaces.

use ratatui::layout::{Constraint, Layout, Rect};

use super::state::Pane;

/// Width of the wide settings rail, including its border.
pub const SETTINGS_WIDTH: u16 = 32;

/// Minimum width for the wide layout.
pub const WIDE_MIN_WIDTH: u16 = 90;

/// Minimum height for the wide layout.
pub const WIDE_MIN_HEIGHT: u16 = 20;

/// The terminal is wide enough for the persistent settings rail.
pub fn is_wide(width: u16, height: u16) -> bool {
    width >= WIDE_MIN_WIDTH && height >= WIDE_MIN_HEIGHT
}

/// Which interface the frame drew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Table and settings rail side by side.
    Wide,
    /// Narrow terminal showing the folder table and status.
    NarrowFolders,
    /// Narrow terminal showing only the settings pane.
    NarrowSettings,
}

/// The areas the interface is drawn into for one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub mode: Mode,
    pub wide: bool,
    pub header: Rect,
    pub content: Rect,
    pub table: Rect,
    pub settings: Rect,
    pub status: Rect,
    pub footer: Rect,
}

/// Split `area` into the header, content, table, settings, status, and footer.
///
/// Wide terminals put a fixed-width settings rail on the right of the content.
/// Narrow terminals show either the folder table with its status panel, or the
/// settings pane alone; the unused areas are zero-sized.
pub fn plan(area: Rect, pane: Pane) -> Plan {
    let wide = is_wide(area.width, area.height);
    let header_height = if area.height >= 20 { 4 } else { 3 };

    if wide {
        let [header, content, status, footer] = Layout::vertical([
            Constraint::Length(header_height),
            Constraint::Min(4),
            Constraint::Length(5),
            Constraint::Length(2),
        ])
        .areas(area);
        let [table, settings] =
            Layout::horizontal([Constraint::Min(0), Constraint::Length(SETTINGS_WIDTH)])
                .areas(content);
        Plan {
            mode: Mode::Wide,
            wide,
            header,
            content,
            table,
            settings,
            status,
            footer,
        }
    } else if pane == Pane::Settings {
        let [header, content, footer] = Layout::vertical([
            Constraint::Length(header_height),
            Constraint::Min(0),
            Constraint::Length(2),
        ])
        .areas(area);
        let zero = Rect::new(content.x, content.y, 0, 0);
        Plan {
            mode: Mode::NarrowSettings,
            wide,
            header,
            content,
            table: zero,
            settings: content,
            status: Rect::new(area.x, footer.y, area.width, 0),
            footer,
        }
    } else {
        let [header, content, status, footer] = Layout::vertical([
            Constraint::Length(header_height),
            Constraint::Min(4),
            Constraint::Length(5),
            Constraint::Length(2),
        ])
        .areas(area);
        let settings = Rect::new(content.x.saturating_add(content.width), content.y, 0, 0);
        Plan {
            mode: Mode::NarrowFolders,
            wide,
            header,
            content,
            table: content,
            settings,
            status,
            footer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use ratatui::widgets::Block;

    #[test]
    fn wide_at_90_by_20() {
        let plan = plan(Rect::new(0, 0, 90, 20), Pane::Folders);

        assert_eq!(plan.mode, Mode::Wide);
        assert!(plan.wide);
        assert_eq!(plan.header.height, 4);
        assert_eq!(plan.content.height, 9);
        assert_eq!(plan.table.width, 58);
        assert_eq!(plan.settings.width, SETTINGS_WIDTH);
        assert_eq!(plan.table.width + plan.settings.width, plan.content.width);
        assert_eq!(plan.table.height, plan.content.height);
        assert_eq!(plan.settings.height, plan.content.height);
        assert_eq!(plan.status.height, 5);
        assert_eq!(plan.footer.height, 2);
        assert_eq!(Block::bordered().inner(plan.settings).height, 7);
    }

    #[test]
    fn narrow_when_too_small_in_width() {
        let plan = plan(Rect::new(0, 0, 89, 24), Pane::Folders);

        assert_eq!(plan.mode, Mode::NarrowFolders);
        assert!(!plan.wide);
        assert_eq!(plan.header.height, 4);
        assert_eq!(plan.table, plan.content);
        assert_eq!(plan.settings.width, 0);
        assert_eq!(plan.settings.height, 0);
        assert_eq!(plan.status.height, 5);
        assert_eq!(plan.footer.height, 2);
    }

    #[test]
    fn narrow_when_too_small_in_height() {
        let plan = plan(Rect::new(0, 0, 90, 19), Pane::Folders);

        assert_eq!(plan.mode, Mode::NarrowFolders);
        assert!(!plan.wide);
        assert_eq!(plan.header.height, 3);
        assert_eq!(plan.table, plan.content);
        assert_eq!(plan.settings.width, 0);
    }

    #[test]
    fn narrow_at_the_minimum_size() {
        let plan = plan(Rect::new(0, 0, 56, 16), Pane::Folders);

        assert_eq!(plan.mode, Mode::NarrowFolders);
        assert!(!plan.wide);
        assert_eq!(plan.header.height, 3);
        assert_eq!(plan.table, plan.content);
        assert_eq!(plan.table.height, 6);
        assert_eq!(plan.settings.width, 0);
        assert_eq!(plan.status.height, 5);
        assert_eq!(plan.footer.height, 2);
    }

    #[test]
    fn narrow_settings_fills_the_content_without_a_status() {
        let plan = plan(Rect::new(0, 0, 56, 16), Pane::Settings);

        assert_eq!(plan.mode, Mode::NarrowSettings);
        assert!(!plan.wide);
        assert_eq!(plan.header.height, 3);
        assert_eq!(plan.settings, plan.content);
        assert_eq!(plan.settings.height, 11);
        assert_eq!(Block::bordered().inner(plan.settings).height, 9);
        assert_eq!(plan.table.width, 0);
        assert_eq!(plan.table.height, 0);
        assert_eq!(plan.status.height, 0);
        assert_eq!(plan.footer.height, 2);
    }

    #[test]
    fn narrow_settings_keeps_the_four_row_header_when_tall() {
        let plan = plan(Rect::new(0, 0, 89, 24), Pane::Settings);

        assert_eq!(plan.mode, Mode::NarrowSettings);
        assert_eq!(plan.header.height, 4);
        assert_eq!(plan.settings, plan.content);
        assert_eq!(plan.status.height, 0);
    }
}
