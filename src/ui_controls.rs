use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const DISPLAY_SPEEDS: [u64; 7] = [2, 10, 30, 120, 500, 1_000, u64::MAX];

pub struct UiState {
    pub frozen: bool,
    pub explanations: bool,
    pub color: bool,
    pub addresses: bool,
    pub show_modules: bool,
    pub details: bool,
    pub help: bool,
    pub selected_from_end: usize,
    pub speed: u64,
}

impl UiState {
    pub fn new(speed: u64, color: bool) -> Self {
        Self {
            frozen: false,
            explanations: true,
            color,
            addresses: true,
            show_modules: true,
            details: false,
            help: false,
            selected_from_end: 0,
            speed,
        }
    }

    /// Apply one key press. Returns false when the UI should quit.
    pub fn handle_key(&mut self, key: KeyEvent, history_len: usize) -> bool {
        if is_quit_key(key) {
            return false;
        }
        match key.code {
            KeyCode::Char(' ') => {
                self.frozen = !self.frozen;
                self.selected_from_end = 0;
            }
            KeyCode::Char('e') => self.explanations = !self.explanations,
            KeyCode::Char('c') => self.color = !self.color,
            KeyCode::Char('a') => self.addresses = !self.addresses,
            KeyCode::Char('m') => self.show_modules = !self.show_modules,
            KeyCode::Char('d') => self.details = !self.details,
            KeyCode::Char('h') => self.help = !self.help,
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.speed = DISPLAY_SPEEDS
                    .iter()
                    .copied()
                    .find(|rate| *rate > self.speed)
                    .unwrap_or(u64::MAX)
            }
            KeyCode::Char('-') => {
                self.speed = DISPLAY_SPEEDS
                    .iter()
                    .rev()
                    .copied()
                    .find(|rate| *rate < self.speed)
                    .unwrap_or(2)
            }
            KeyCode::Up => {
                self.frozen = true;
                self.selected_from_end = self
                    .selected_from_end
                    .saturating_add(1)
                    .min(history_len.saturating_sub(1));
            }
            KeyCode::Down => {
                self.selected_from_end = self.selected_from_end.saturating_sub(1);
            }
            KeyCode::Home => {
                self.frozen = true;
                self.selected_from_end = history_len.saturating_sub(1);
            }
            KeyCode::End => {
                self.selected_from_end = 0;
                self.frozen = false;
            }
            KeyCode::PageUp => {
                self.frozen = true;
                self.selected_from_end = self
                    .selected_from_end
                    .saturating_add(20)
                    .min(history_len.saturating_sub(1));
            }
            KeyCode::PageDown => {
                self.selected_from_end = self.selected_from_end.saturating_sub(20);
            }
            _ => {}
        }
        true
    }
}

pub fn is_quit_key(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_c_quits_instead_of_toggling_color() {
        assert!(is_quit_key(KeyEvent::new(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL
        )));
        assert!(!is_quit_key(KeyEvent::new(
            KeyCode::Char('c'),
            KeyModifiers::NONE
        )));
    }

    #[test]
    fn quit_and_escape_keys_are_recognized() {
        assert!(is_quit_key(KeyEvent::new(
            KeyCode::Char('q'),
            KeyModifiers::NONE
        )));
        assert!(is_quit_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    }

    #[test]
    fn every_display_toggle_is_independent_and_reversible() {
        let mut state = UiState::new(500, true);
        for (key, field) in [
            (KeyCode::Char('e'), 0),
            (KeyCode::Char('c'), 1),
            (KeyCode::Char('a'), 2),
            (KeyCode::Char('m'), 3),
            (KeyCode::Char('d'), 4),
            (KeyCode::Char('h'), 5),
        ] {
            let before = [
                state.explanations,
                state.color,
                state.addresses,
                state.show_modules,
                state.details,
                state.help,
            ];
            assert!(state.handle_key(KeyEvent::new(key, KeyModifiers::NONE), 100));
            let after = [
                state.explanations,
                state.color,
                state.addresses,
                state.show_modules,
                state.details,
                state.help,
            ];
            for index in 0..before.len() {
                assert_eq!(
                    after[index],
                    if index == field {
                        !before[index]
                    } else {
                        before[index]
                    }
                );
            }
            assert!(state.handle_key(KeyEvent::new(key, KeyModifiers::NONE), 100));
        }
        assert!(state.explanations && state.color && state.addresses && state.show_modules);
        assert!(!state.details && !state.help);
    }

    #[test]
    fn speed_controls_step_through_all_modes_and_clamp() {
        let mut state = UiState::new(2, true);
        let faster = KeyEvent::new(KeyCode::Char('+'), KeyModifiers::NONE);
        let slower = KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE);
        for speed in [10, 30, 120, 500, 1_000, u64::MAX] {
            assert!(state.handle_key(faster, 0));
            assert_eq!(state.speed, speed);
        }
        assert!(state.handle_key(faster, 0));
        assert_eq!(state.speed, u64::MAX);
        for speed in [1_000, 500, 120, 30, 10, 2] {
            assert!(state.handle_key(slower, 0));
            assert_eq!(state.speed, speed);
        }
        assert!(state.handle_key(slower, 0));
        assert_eq!(state.speed, 2);
        state.speed = 120;
        assert!(state.handle_key(KeyEvent::new(KeyCode::Char('='), KeyModifiers::NONE), 0));
        assert_eq!(state.speed, 500);
    }

    #[test]
    fn freeze_and_history_navigation_are_bounded() {
        let mut state = UiState::new(500, true);
        assert!(state.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE), 4));
        assert!(state.frozen);
        assert_eq!(state.selected_from_end, 1);
        assert!(state.handle_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE), 4));
        assert_eq!(state.selected_from_end, 3);
        assert!(state.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE), 4));
        assert_eq!(state.selected_from_end, 3);
        assert!(state.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE), 4));
        assert_eq!(state.selected_from_end, 2);
        assert!(state.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE), 4));
        assert_eq!(state.selected_from_end, 0);
        assert!(state.handle_key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE), 4));
        assert_eq!(state.selected_from_end, 3);
        assert!(state.handle_key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE), 4));
        assert!(!state.frozen);
        assert_eq!(state.selected_from_end, 0);
        assert!(state.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE), 0));
        assert_eq!(state.selected_from_end, 0);
    }

    #[test]
    fn space_toggles_freeze_without_resetting_capture_state() {
        let mut state = UiState::new(500, true);
        state.selected_from_end = 7;
        let space = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE);
        assert!(state.handle_key(space, 20));
        assert!(state.frozen);
        assert_eq!(state.selected_from_end, 0);
        assert!(state.handle_key(space, 20));
        assert!(!state.frozen);
    }
}
