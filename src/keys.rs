//! Which key does what. The only place that names keys.

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::app::Action;

const PLAIN: KeyModifiers = KeyModifiers::NONE;

const KEYS: [(KeyModifiers, KeyCode, Action); 21] = [
    (PLAIN, KeyCode::Up, Action::Up),
    (PLAIN, KeyCode::Char('k'), Action::Up),
    (PLAIN, KeyCode::Down, Action::Down),
    (PLAIN, KeyCode::Char('j'), Action::Down),
    (PLAIN, KeyCode::Right, Action::Open),
    (PLAIN, KeyCode::Char('l'), Action::Open),
    (PLAIN, KeyCode::Enter, Action::Open),
    (PLAIN, KeyCode::Left, Action::Back),
    (PLAIN, KeyCode::Char('h'), Action::Back),
    (PLAIN, KeyCode::Esc, Action::Leave),
    (PLAIN, KeyCode::Char('q'), Action::Quit),
    (KeyModifiers::CONTROL, KeyCode::Char('c'), Action::Quit),
    (PLAIN, KeyCode::Tab, Action::NextGroup),
    (PLAIN, KeyCode::BackTab, Action::PreviousGroup),
    (PLAIN, KeyCode::Char('g'), Action::First),
    (PLAIN, KeyCode::Char('G'), Action::Last),
    (PLAIN, KeyCode::PageUp, Action::PageUp),
    (PLAIN, KeyCode::PageDown, Action::PageDown),
    (PLAIN, KeyCode::Char(' '), Action::PageDown),
    (PLAIN, KeyCode::Char('y'), Action::Copy),
    (PLAIN, KeyCode::Char('r'), Action::Refresh),
];

pub fn action(key: &KeyEvent) -> Option<Action> {
    // Shift is already in the key itself: `G` and BackTab are keys of their own.
    let pressed = (key.modifiers - KeyModifiers::SHIFT, key.code);
    let mut keys = KEYS.iter();
    keys.find_map(|(modifiers, code, action)| (pressed == (*modifiers, *code)).then_some(*action))
}

pub fn mouse_action(mouse: &MouseEvent) -> Option<Action> {
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => Some(Action::Click { y: mouse.row }),
        MouseEventKind::ScrollUp => Some(Action::Up),
        MouseEventKind::ScrollDown => Some(Action::Down),
        _ => None,
    }
}

/// The keys the footer explains. `nested` is false on the first page.
pub fn hints(nested: bool) -> &'static str {
    if nested {
        "↑↓ select   → open   ← back   Tab next section   y copy   q close"
    } else {
        "↑↓ select   → open   Tab next section   y copy   Esc close"
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEventKind};

    use super::*;

    fn press(code: KeyCode, modifiers: KeyModifiers) -> Option<Action> {
        action(&KeyEvent::new(code, modifiers))
    }

    #[test]
    fn every_key_of_the_contract_and_the_mock_does_its_work() {
        for (code, expected) in [
            (KeyCode::Up, Action::Up),
            (KeyCode::Char('k'), Action::Up),
            (KeyCode::Down, Action::Down),
            (KeyCode::Char('j'), Action::Down),
            (KeyCode::Right, Action::Open),
            (KeyCode::Char('l'), Action::Open),
            (KeyCode::Enter, Action::Open),
            (KeyCode::Left, Action::Back),
            (KeyCode::Char('h'), Action::Back),
            (KeyCode::Esc, Action::Leave),
            (KeyCode::Char('q'), Action::Quit),
            (KeyCode::Tab, Action::NextGroup),
            (KeyCode::Char('g'), Action::First),
            (KeyCode::PageUp, Action::PageUp),
            (KeyCode::PageDown, Action::PageDown),
            (KeyCode::Char(' '), Action::PageDown),
            (KeyCode::Char('y'), Action::Copy),
            (KeyCode::Char('r'), Action::Refresh),
        ] {
            assert_eq!(press(code, KeyModifiers::NONE), Some(expected), "{code:?}");
        }
    }

    #[test]
    fn shift_matters_only_where_it_makes_another_key() {
        let shift = KeyModifiers::SHIFT;
        assert_eq!(press(KeyCode::Char('G'), shift), Some(Action::Last));
        assert_eq!(
            press(KeyCode::Char('G'), KeyModifiers::NONE),
            Some(Action::Last)
        );
        assert_eq!(press(KeyCode::BackTab, shift), Some(Action::PreviousGroup));
        assert_eq!(press(KeyCode::Down, shift), Some(Action::Down));
    }

    #[test]
    fn control_c_quits_and_no_other_chord_does_anything() {
        assert_eq!(
            press(KeyCode::Char('c'), KeyModifiers::CONTROL),
            Some(Action::Quit)
        );
        assert_eq!(press(KeyCode::Char('c'), KeyModifiers::NONE), None);
        for modifiers in [
            KeyModifiers::CONTROL,
            KeyModifiers::ALT,
            KeyModifiers::SUPER,
        ] {
            assert_eq!(press(KeyCode::Char('q'), modifiers), None);
            assert_eq!(press(KeyCode::Down, modifiers), None);
        }
    }

    #[test]
    fn the_mouse_clicks_and_scrolls() {
        let mouse = |kind| {
            mouse_action(&MouseEvent {
                kind,
                column: 3,
                row: 7,
                modifiers: KeyModifiers::NONE,
            })
        };
        let left = MouseButton::Left;
        assert_eq!(
            mouse(MouseEventKind::Down(left)),
            Some(Action::Click { y: 7 })
        );
        assert_eq!(mouse(MouseEventKind::ScrollUp), Some(Action::Up));
        assert_eq!(mouse(MouseEventKind::ScrollDown), Some(Action::Down));
        assert_eq!(mouse(MouseEventKind::Up(left)), None);
        assert_eq!(mouse(MouseEventKind::Down(MouseButton::Right)), None);
    }
}
