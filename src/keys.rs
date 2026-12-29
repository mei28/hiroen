//! Which key does what. The only place that names keys.

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::app::Action;

/// The keys of each action when nothing else is set. None of them needs a modifier.
const STANDARD: [(Action, &[KeyCode]); 14] = [
    (Action::Up, &[KeyCode::Up, KeyCode::Char('k')]),
    (Action::Down, &[KeyCode::Down, KeyCode::Char('j')]),
    (Action::PageUp, &[KeyCode::PageUp]),
    (Action::PageDown, &[KeyCode::PageDown, KeyCode::Char(' ')]),
    (Action::First, &[KeyCode::Char('g')]),
    (Action::Last, &[KeyCode::Char('G')]),
    (Action::NextGroup, &[KeyCode::Tab]),
    (Action::PreviousGroup, &[KeyCode::BackTab]),
    (
        Action::Open,
        &[KeyCode::Right, KeyCode::Char('l'), KeyCode::Enter],
    ),
    (Action::Back, &[KeyCode::Left, KeyCode::Char('h')]),
    (Action::Leave, &[KeyCode::Esc]),
    (Action::Quit, &[KeyCode::Char('q')]),
    (Action::Copy, &[KeyCode::Char('y')]),
    (Action::Refresh, &[KeyCode::Char('r')]),
];

/// Closes hiroen whatever the other keys do, so that there is always a way out.
const CONTROL_C: Key = Key {
    modifiers: KeyModifiers::CONTROL,
    code: KeyCode::Char('c'),
};

/// A key and the modifiers held with it, in the form the terminal's parser gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    modifiers: KeyModifiers,
    code: KeyCode,
}

impl Key {
    /// As the footer writes it.
    fn label(self) -> String {
        match self.code {
            KeyCode::Up => "↑".into(),
            KeyCode::Down => "↓".into(),
            KeyCode::Left => "←".into(),
            KeyCode::Right => "→".into(),
            code => code.to_string(),
        }
    }
}

/// The keys of every action, one binding for each. Ctrl-C is in none of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys(Vec<Binding>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Binding {
    action: Action,
    keys: Vec<Key>,
}

impl Default for Keys {
    fn default() -> Self {
        let plain = |code: &KeyCode| Key {
            modifiers: KeyModifiers::NONE,
            code: *code,
        };
        let bindings = STANDARD.iter().map(|(action, codes)| Binding {
            action: *action,
            keys: codes.iter().map(plain).collect(),
        });
        Self(bindings.collect())
    }
}

impl Keys {
    pub fn action(&self, key: &KeyEvent) -> Option<Action> {
        let pressed = Key {
            // Shift is already in the key itself: `G` and BackTab are keys of their own.
            modifiers: key.modifiers - KeyModifiers::SHIFT,
            code: key.code,
        };
        if pressed == CONTROL_C {
            return Some(Action::Quit);
        }
        let mut bindings = self.0.iter();
        let binding = bindings.find(|binding| binding.keys.contains(&pressed))?;
        Some(binding.action)
    }

    /// What the footer explains, each with the first key of its action.
    pub fn hints(&self) -> Hints {
        let hint = |actions: &[Action], what: &str| {
            let first = actions.iter().filter_map(|action| self.first(*action));
            let keys: String = first.map(Key::label).collect();
            format!("{keys} {what}")
        };
        let select = hint(&[Action::Up, Action::Down], "select");
        let open = hint(&[Action::Open], "open");
        let back = hint(&[Action::Back], "back");
        let next = hint(&[Action::NextGroup], "next section");
        let copy = hint(&[Action::Copy], "copy");
        let leave = hint(&[Action::Leave], "close");
        let quit = hint(&[Action::Quit], "close");
        Hints {
            first_page: [&*select, &open, &next, &copy, &leave].join(BETWEEN_HINTS),
            nested: [&*select, &open, &back, &next, &copy, &quit].join(BETWEEN_HINTS),
        }
    }

    fn first(&self, action: Action) -> Option<Key> {
        let mut bindings = self.0.iter();
        let binding = bindings.find(|binding| binding.action == action)?;
        binding.keys.first().copied()
    }
}

const BETWEEN_HINTS: &str = "   ";

/// The keys the footer explains, as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hints {
    pub first_page: String,
    /// On a page that was opened from another one.
    pub nested: String,
}

pub fn mouse_action(mouse: &MouseEvent) -> Option<Action> {
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => Some(Action::Click { y: mouse.row }),
        MouseEventKind::ScrollUp => Some(Action::Up),
        MouseEventKind::ScrollDown => Some(Action::Down),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEventKind};

    use super::*;

    fn action(key: &KeyEvent) -> Option<Action> {
        Keys::default().action(key)
    }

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
