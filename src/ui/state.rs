//! Interaction state for the TUI: pane, control focus, and click regions.

use ratatui_interact::state::FocusManager;
use ratatui_interact::traits::ClickRegionRegistry;

use crate::app::{App, Phase};

/// Which half of the interface owns keyboard focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    Folders,
    Settings,
}

/// A focusable control in the Settings pane.
///
/// The order of the variants matches the top-to-bottom pane order and is the
/// order used for Up/Down navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    Format,
    Compression,
    KeepRoot,
    Overwrite,
    PrimaryAction,
    SecondaryAction,
}

/// Something the mouse can point at.
///
/// Issue 05 adds the header tabs, table rows, and row markers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickTarget {
    Control(Control),
}

static SELECTING_CONTROLS: [Control; 5] = [
    Control::Format,
    Control::Compression,
    Control::KeepRoot,
    Control::Overwrite,
    Control::PrimaryAction,
];

static INDEXING_CONTROLS: [Control; 2] = [Control::PrimaryAction, Control::SecondaryAction];

static ACTION_ONLY_CONTROLS: [Control; 1] = [Control::PrimaryAction];

/// The controls that can take focus in `phase`.
fn controls_for(phase: Phase) -> &'static [Control] {
    match phase {
        Phase::Indexing => &INDEXING_CONTROLS,
        Phase::Selecting => &SELECTING_CONTROLS,
        Phase::Running | Phase::Finished => &ACTION_ONLY_CONTROLS,
    }
}

/// Everything the interface needs beyond the domain state in [`App`].
pub struct UiState {
    pub pane: Pane,
    pub focus: FocusManager<Control>,
    pub clicks: ClickRegionRegistry<ClickTarget>,
    last_phase: Option<Phase>,
    last_control: Option<Control>,
}

impl UiState {
    pub fn new() -> Self {
        Self {
            pane: Pane::Folders,
            focus: FocusManager::new(),
            clicks: ClickRegionRegistry::new(),
            last_phase: None,
            last_control: None,
        }
    }

    /// Rebuild the focus list when the application changes phase.
    ///
    /// Focus is restored to the remembered control when it still exists in the
    /// new phase; otherwise the table takes focus back.
    pub fn sync_phase(&mut self, app: &App) {
        self.rebuild_focus(app.phase);
    }

    pub fn toggle_pane(&mut self) {
        match self.pane {
            Pane::Folders => {
                self.pane = Pane::Settings;
                match self.last_control {
                    Some(control) => self.focus_control(control),
                    None => {
                        self.focus.first();
                        self.remember_focus();
                    }
                }
            }
            Pane::Settings => self.pane = Pane::Folders,
        }
    }

    /// Focus `control` when the current phase offers it.
    pub fn focus_control(&mut self, control: Control) {
        self.focus.set(control);
        self.remember_focus();
    }

    pub fn focus_next_control(&mut self) {
        self.focus.next();
        self.remember_focus();
    }

    pub fn focus_previous_control(&mut self) {
        self.focus.prev();
        self.remember_focus();
    }

    fn remember_focus(&mut self) {
        if let Some(control) = self.focus.current() {
            self.last_control = Some(*control);
        }
    }

    fn rebuild_focus(&mut self, phase: Phase) {
        if self.last_phase == Some(phase) {
            return;
        }

        let previous = self.last_control;
        let controls = controls_for(phase);

        self.focus.clear();
        self.focus.register_all(controls.iter().copied());

        match previous {
            Some(control) if controls.contains(&control) => self.focus.set(control),
            Some(_) => self.pane = Pane::Folders,
            None => {}
        }

        self.last_phase = Some(phase);
        self.remember_focus();
    }
}

impl Default for UiState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn focused(ui: &UiState) -> Vec<Control> {
        ui.focus.elements().to_vec()
    }

    #[test]
    fn new_starts_on_the_folder_table() {
        let ui = UiState::new();

        assert_eq!(ui.pane, Pane::Folders);
        assert!(!ui.focus.has_focus());
        assert!(ui.clicks.is_empty());
        assert_eq!(ui.last_phase, None);
        assert_eq!(ui.last_control, None);
    }

    #[test]
    fn toggle_pane_round_trips() {
        let mut ui = UiState::new();

        ui.toggle_pane();
        assert_eq!(ui.pane, Pane::Settings);
        ui.toggle_pane();
        assert_eq!(ui.pane, Pane::Folders);
    }

    #[test]
    fn entering_the_pane_restores_the_last_control() {
        let mut ui = UiState::new();
        ui.rebuild_focus(Phase::Selecting);
        ui.focus_control(Control::Overwrite);
        ui.toggle_pane();
        ui.toggle_pane();

        ui.toggle_pane();

        assert_eq!(ui.pane, Pane::Settings);
        assert_eq!(ui.focus.current(), Some(&Control::Overwrite));
    }

    #[test]
    fn entering_the_pane_the_first_time_focuses_the_first_control() {
        let mut ui = UiState::new();
        ui.rebuild_focus(Phase::Selecting);

        ui.toggle_pane();

        assert_eq!(ui.pane, Pane::Settings);
        assert_eq!(ui.focus.current(), Some(&Control::Format));
    }

    #[test]
    fn selecting_offers_the_settings_and_the_primary_action() {
        let mut ui = UiState::new();
        ui.rebuild_focus(Phase::Selecting);

        assert_eq!(focused(&ui), SELECTING_CONTROLS.to_vec());
        assert_eq!(ui.focus.current(), Some(&Control::Format));
    }

    #[test]
    fn indexing_offers_the_scan_actions() {
        let mut ui = UiState::new();
        ui.rebuild_focus(Phase::Indexing);

        assert_eq!(focused(&ui), INDEXING_CONTROLS.to_vec());
        assert_eq!(ui.focus.current(), Some(&Control::PrimaryAction));
    }

    #[test]
    fn running_and_finished_offer_only_the_primary_action() {
        let mut ui = UiState::new();
        ui.rebuild_focus(Phase::Running);
        assert_eq!(focused(&ui), vec![Control::PrimaryAction]);

        ui.rebuild_focus(Phase::Finished);
        assert_eq!(focused(&ui), vec![Control::PrimaryAction]);
    }

    #[test]
    fn focus_restores_when_the_control_survives_the_phase_change() {
        let mut ui = UiState::new();
        ui.rebuild_focus(Phase::Selecting);
        ui.focus_control(Control::PrimaryAction);

        ui.rebuild_focus(Phase::Indexing);

        assert_eq!(ui.focus.current(), Some(&Control::PrimaryAction));
        assert_eq!(ui.pane, Pane::Folders);
    }

    #[test]
    fn a_lost_control_returns_focus_to_the_table() {
        let mut ui = UiState::new();
        ui.rebuild_focus(Phase::Selecting);
        ui.focus_control(Control::Overwrite);
        ui.pane = Pane::Settings;

        ui.rebuild_focus(Phase::Running);

        assert_eq!(ui.pane, Pane::Folders);
        assert_eq!(ui.focus.current(), Some(&Control::PrimaryAction));
    }

    #[test]
    fn same_phase_keeps_the_current_control() {
        let mut ui = UiState::new();
        ui.rebuild_focus(Phase::Selecting);
        ui.focus_control(Control::Overwrite);

        ui.rebuild_focus(Phase::Selecting);

        assert_eq!(ui.focus.current(), Some(&Control::Overwrite));
    }

    #[test]
    fn next_and_previous_wrap_and_are_remembered() {
        let mut ui = UiState::new();
        ui.rebuild_focus(Phase::Selecting);
        ui.focus_control(Control::Format);

        ui.focus_previous_control();
        assert_eq!(ui.focus.current(), Some(&Control::PrimaryAction));
        assert_eq!(ui.last_control, Some(Control::PrimaryAction));

        ui.focus_next_control();
        assert_eq!(ui.focus.current(), Some(&Control::Format));
        assert_eq!(ui.last_control, Some(Control::Format));
    }
}
