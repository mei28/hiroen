//! Which key does what. The only place that names keys.

use std::{fmt, str::FromStr};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use thiserror::Error;

use crate::{
    app::Action,
    terminal::input::{self, Input, Parser},
};

/// An action by its name in the configuration, with the keys it has without one.
type Standard = (&'static str, Action, &'static [KeyCode]);

/// All actions, in groups with a title. None of these keys needs a modifier.
const STANDARD: [(&str, &[Standard]); 3] = [
    (
        "MOVE",
        &[
            ("up", Action::Up, &[KeyCode::Up, KeyCode::Char('k')]),
            ("down", Action::Down, &[KeyCode::Down, KeyCode::Char('j')]),
            ("page_up", Action::PageUp, &[KeyCode::PageUp]),
            (
                "page_down",
                Action::PageDown,
                &[KeyCode::PageDown, KeyCode::Char(' ')],
            ),
            ("first", Action::First, &[KeyCode::Char('g')]),
            ("last", Action::Last, &[KeyCode::Char('G')]),
            ("next_section", Action::NextGroup, &[KeyCode::Tab]),
            (
                "previous_section",
                Action::PreviousGroup,
                &[KeyCode::BackTab],
            ),
        ],
    ),
    (
        "OPEN AND CLOSE",
        &[
            (
                "open",
                Action::Open,
                &[KeyCode::Right, KeyCode::Char('l'), KeyCode::Enter],
            ),
            ("history", Action::History, &[KeyCode::Char('H')]),
            ("back", Action::Back, &[KeyCode::Left, KeyCode::Char('h')]),
            ("back_or_close", Action::Leave, &[KeyCode::Esc]),
            ("close", Action::Quit, &[KeyCode::Char('q')]),
        ],
    ),
    (
        "OTHER",
        &[
            ("copy", Action::Copy, &[KeyCode::Char('y')]),
            ("refresh", Action::Refresh, &[KeyCode::Char('r')]),
            ("search", Action::Search, &[KeyCode::Char('/')]),
            ("help", Action::Help, &[KeyCode::Char('?')]),
        ],
    ),
];

fn standard() -> impl Iterator<Item = &'static Standard> {
    STANDARD.iter().flat_map(|(_, actions)| *actions)
}

/// Closes hiroen whatever the other keys do, so that there is always a way out.
const CONTROL_C: Key = Key {
    modifiers: KeyModifiers::CONTROL,
    code: KeyCode::Char('c'),
};

/// The modifiers, as the configuration and as the footer writes them.
const MODIFIERS: [(KeyModifiers, &str, &str); 3] = [
    (KeyModifiers::CONTROL, "ctrl", "Ctrl"),
    (KeyModifiers::ALT, "alt", "Alt"),
    (KeyModifiers::SHIFT, "shift", "Shift"),
];

/// The keys with a name, in the same two forms. Any other key is the character it types.
const NAMED: [(KeyCode, &str, &str); 11] = [
    (KeyCode::Up, "up", "↑"),
    (KeyCode::Down, "down", "↓"),
    (KeyCode::Left, "left", "←"),
    (KeyCode::Right, "right", "→"),
    (KeyCode::Enter, "enter", "Enter"),
    (KeyCode::Esc, "esc", "Esc"),
    (KeyCode::Tab, "tab", "Tab"),
    (KeyCode::Char(' '), "space", "Space"),
    (KeyCode::Backspace, "backspace", "Backspace"),
    (KeyCode::PageUp, "pageup", "PageUp"),
    (KeyCode::PageDown, "pagedown", "PageDown"),
];

/// A key and the modifiers held with it, in the form the terminal's parser gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    modifiers: KeyModifiers,
    code: KeyCode,
}

impl Key {
    /// The key hiroen reads when a terminal sends this one. None when that is not one key.
    fn through_a_terminal(self) -> Option<Self> {
        let sent = input::bytes(&KeyEvent::new(self.code, self.modifiers))?;
        let mut parser = Parser::default();
        let mut inputs = parser.feed(&sent);
        inputs.extend(parser.take_escape());
        match inputs[..] {
            [
                Input::Key(KeyEvent {
                    modifiers, code, ..
                }),
            ] => Some(Self { modifiers, code }),
            _ => None,
        }
    }

    /// Shift makes another sign of it, and the keyboard decides which. Ctrl would hide that.
    fn is_shifted_sign(self) -> bool {
        let held = self.modifiers - KeyModifiers::ALT;
        held == KeyModifiers::SHIFT && matches!(self.code, KeyCode::Char(_))
    }

    /// As it is on the keyboard, where Shift-Tab is no key of its own.
    fn pressed(self) -> (KeyModifiers, KeyCode) {
        match self.code {
            KeyCode::BackTab => (self.modifiers | KeyModifiers::SHIFT, KeyCode::Tab),
            code => (self.modifiers, code),
        }
    }

    /// As the footer writes it.
    fn label(self) -> String {
        let (modifiers, code) = self.pressed();
        let held = MODIFIERS
            .iter()
            .filter(|(modifier, ..)| modifiers.contains(*modifier));
        let held: String = held.map(|(.., label)| format!("{label}-")).collect();
        let name = match NAMED.iter().find(|(named, ..)| *named == code) {
            Some((.., label)) => (*label).to_owned(),
            // Ctrl does not tell `n` from `N`, and the capital is the usual way to write it.
            None if modifiers.contains(KeyModifiers::CONTROL) => code.to_string().to_uppercase(),
            None => code.to_string(),
        };
        held + &name
    }
}

/// Why a text names no key that can be set.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum KeyError {
    #[error(
        "hiroen does not know the key {0:?}. It knows any character and {names}, each also after \
         ctrl+, alt+ or shift+",
        names = NAMED.map(|(_, name, _)| name).join(", ")
    )]
    Unknown(String),
    /// The terminal sends the same for both, or this is another way to write a key with a name.
    #[error(
        "{written:?} and {key:?} are the same key in a terminal, write {key:?}",
        key = key.to_string()
    )]
    Same { written: String, key: Key },
    /// Written as the footer does.
    #[error("the name of {written:?} in this file is {key:?}", key = key.to_string())]
    Label { written: String, key: Key },
    #[error("a terminal sends the character that shift types, write that instead of {0:?}")]
    Shifted(String),
    #[error("a terminal does not send {0:?} as a key that hiroen can read, choose another one")]
    Unreadable(String),
    #[error("ctrl+c always closes hiroen and cannot be set, leave it out")]
    AlwaysCloses,
}

impl FromStr for Key {
    type Err = KeyError;

    /// Reads the notation of the configuration, such as `ctrl+n`.
    fn from_str(text: &str) -> Result<Self, KeyError> {
        let unknown = || KeyError::Unknown(text.to_owned());
        let (modifiers, name) = split_modifiers(text);
        let labelled = NAMED.iter().find(|(.., label)| *label == name);
        let code = labelled.map(|(code, ..)| *code);
        let key = match code.or_else(|| code_named(name)).ok_or_else(unknown)? {
            KeyCode::Tab if modifiers.contains(KeyModifiers::SHIFT) => Self {
                modifiers: modifiers - KeyModifiers::SHIFT,
                code: KeyCode::BackTab,
            },
            code => Self { modifiers, code },
        };
        match key.through_a_terminal() {
            None if key.is_shifted_sign() => Err(KeyError::Shifted(text.to_owned())),
            None => Err(KeyError::Unreadable(text.to_owned())),
            Some(CONTROL_C) => Err(KeyError::AlwaysCloses),
            Some(read) if labelled.is_some() => Err(KeyError::Label {
                written: text.to_owned(),
                key: read,
            }),
            // A space has a name, so that every key has one notation.
            Some(read) if read != key || name == " " => Err(KeyError::Same {
                written: text.to_owned(),
                key: read,
            }),
            Some(_) => Ok(key),
        }
    }
}

/// The notation `from_str` reads.
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (modifiers, code) = self.pressed();
        for (modifier, name, _) in MODIFIERS {
            if modifiers.contains(modifier) {
                write!(f, "{name}+")?;
            }
        }
        match NAMED.iter().find(|(named, ..)| *named == code) {
            Some((_, name, _)) => f.write_str(name),
            None => write!(f, "{code}"),
        }
    }
}

/// The modifiers in front of a key, each at most once, and the rest.
fn split_modifiers(text: &str) -> (KeyModifiers, &str) {
    let mut modifiers = KeyModifiers::NONE;
    let mut rest = text;
    while let Some((modifier, after)) = MODIFIERS.iter().find_map(|(modifier, name, _)| {
        let after = rest.strip_prefix(name)?.strip_prefix('+')?;
        (!modifiers.contains(*modifier)).then_some((*modifier, after))
    }) {
        modifiers |= modifier;
        rest = after;
    }
    (modifiers, rest)
}

fn code_named(name: &str) -> Option<KeyCode> {
    if let Some((code, ..)) = NAMED.iter().find(|(_, known, _)| *known == name) {
        return Some(*code);
    }
    let mut characters = name.chars();
    let character = characters.next()?;
    characters
        .next()
        .is_none()
        .then_some(KeyCode::Char(character))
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
        let bindings = standard().map(|(_, action, codes)| Binding {
            action: *action,
            keys: codes.iter().map(plain).collect(),
        });
        Self(bindings.collect())
    }
}

impl Keys {
    /// The names of the actions in the configuration.
    pub fn action_names() -> impl Iterator<Item = &'static str> {
        standard().map(|(name, ..)| *name)
    }

    /// The action with this name in the configuration.
    pub fn action_named(name: &str) -> Option<Action> {
        let (_, action, _) = standard().find(|(known, ..)| *known == name)?;
        Some(*action)
    }

    /// Gives `action` these keys instead of those it has, and takes them away from the others.
    pub fn bind(&mut self, action: Action, keys: &[Key]) {
        for binding in &mut self.0 {
            if binding.action == action {
                binding.keys = keys.to_vec();
            } else {
                binding.keys.retain(|key| !keys.contains(key));
            }
        }
    }

    pub fn action(&self, key: &KeyEvent) -> Option<Action> {
        let pressed = Key {
            modifiers: key.modifiers,
            code: key.code,
        };
        // Shift is already in `G` and BackTab. With an arrow it matters only if the file says so.
        let without_shift = Key {
            modifiers: key.modifiers - KeyModifiers::SHIFT,
            ..pressed
        };
        if without_shift == CONTROL_C {
            return Some(Action::Quit);
        }
        self.bound(pressed).or_else(|| self.bound(without_shift))
    }

    fn bound(&self, key: Key) -> Option<Action> {
        let mut bindings = self.0.iter();
        let binding = bindings.find(|binding| binding.keys.contains(&key))?;
        Some(binding.action)
    }

    /// What the footer explains, each with the first key of its action. What has no key is left out.
    pub fn hints(&self) -> Hints {
        let label = |action| self.first(action, is_any).map(Key::label);
        let page = |back: Option<String>, own: (Option<String>, &'static str), close: String| {
            line(vec![
                (self.select_label(is_any), "select"),
                (label(Action::Open), "open"),
                (back, "back"),
                own,
                (label(Action::Help), "keys"),
                (label(Action::Copy), "copy"),
                (Some(close), "close"),
            ])
        };
        let back = label(Action::Back).or_else(|| label(Action::Leave));
        let quit = label(Action::Quit).unwrap_or_else(|| CONTROL_C.label());
        let leave = label(Action::Leave).unwrap_or_else(|| quit.clone());
        // The key that opened the list closes it too, so there is always one to name.
        let from_list = back.clone().or_else(|| label(Action::Help));
        let search = (label(Action::Search), "search");
        // `H` works on most pages, but only here is there room for it beside the others.
        let history = (label(Action::History), "history");
        Hints {
            first_page: page(None, search.clone(), leave),
            list: line(vec![(from_list, "back"), (Some(quit.clone()), "close")]),
            nested: page(back.clone(), search, quit.clone()),
            diff: page(back, history, quit),
            typing: self.typing_hints(),
        }
    }

    /// While a search takes the text. A letter is part of it then, and no key for an action.
    fn typing_hints(&self) -> String {
        let is_free = |key: &Key| Edit::by(*key).is_none();
        let label = |action| self.first(action, is_free).map(Key::label);
        line(vec![
            (Some("type".to_owned()), "to narrow"),
            (self.select_label(is_free), "select"),
            (label(Action::Open), "open"),
            (label(Action::NextGroup), "next section"),
            (Some(KeyCode::Esc.to_string()), "clear"),
        ])
    }

    /// What the list of keys shows.
    pub fn groups(&self) -> Vec<Group> {
        let groups = STANDARD.iter().map(|(title, actions)| Group {
            title,
            actions: actions
                .iter()
                .map(|(name, action, _)| (self.labels(*action), name.replace('_', " ")))
                .collect(),
        });
        groups.collect()
    }

    /// All keys of an action, Ctrl-C included.
    fn labels(&self, action: Action) -> String {
        let bindings = self.0.iter().filter(|binding| binding.action == action);
        let own = bindings.flat_map(|binding| &binding.keys);
        let always = (action == Action::Quit).then_some(&CONTROL_C);
        let labels: Vec<_> = own.chain(always).map(|key| key.label()).collect();
        if labels.is_empty() {
            return "no key".to_owned();
        }
        labels.join(" ")
    }

    /// Both keys that move the selection. `↑↓` needs no space in between, `Ctrl-P Ctrl-N` does.
    fn select_label(&self, is_meant: impl Fn(&Key) -> bool) -> Option<String> {
        let keys = [Action::Up, Action::Down].map(|action| self.first(action, &is_meant));
        let labels: Vec<_> = keys.into_iter().flatten().map(Key::label).collect();
        let are_short = labels.iter().all(|label| label.chars().count() == 1);
        let both = labels.join(if are_short { "" } else { " " });
        (!both.is_empty()).then_some(both)
    }

    /// The first of the keys of an action that is meant.
    fn first(&self, action: Action, is_meant: impl Fn(&Key) -> bool) -> Option<Key> {
        let mut bindings = self.0.iter();
        let binding = bindings.find(|binding| binding.action == action)?;
        binding.keys.iter().find(|key| is_meant(key)).copied()
    }
}

fn is_any(_: &Key) -> bool {
    true
}

/// The hints that have a key, as one line.
fn line(hints: Vec<(Option<String>, &str)>) -> String {
    let hints = hints
        .into_iter()
        .filter_map(|(key, what)| Some(format!("{} {what}", key?)));
    hints.collect::<Vec<_>>().join("   ")
}

/// What a key does to the text of a search, whatever action it has elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Insert(char),
    /// Takes the last character away.
    Erase,
    /// Ends the search. No file can take this away.
    Clear,
}

impl Edit {
    pub fn of(key: &KeyEvent) -> Option<Self> {
        Self::by(Key {
            modifiers: key.modifiers,
            code: key.code,
        })
    }

    /// The same for a key of a pasted text, in which a line break and a tab are white space.
    pub fn of_pasted(key: &KeyEvent) -> Option<Self> {
        match key.code {
            KeyCode::Enter | KeyCode::Tab => Some(Self::Insert(' ')),
            _ => Self::of(key),
        }
    }

    fn by(key: Key) -> Option<Self> {
        let is_plain = (key.modifiers - KeyModifiers::SHIFT).is_empty();
        match key.code {
            KeyCode::Char(character) if is_plain => Some(Self::Insert(character)),
            KeyCode::Backspace if is_plain => Some(Self::Erase),
            KeyCode::Esc if is_plain => Some(Self::Clear),
            _ => None,
        }
    }
}

/// The keys the footer explains, as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hints {
    pub first_page: String,
    /// On a page that was opened from another one.
    pub nested: String,
    /// The same on a diff, which cannot be searched and has the key for a history instead.
    pub diff: String,
    /// While a search takes the text.
    pub typing: String,
    /// On the list of keys.
    pub list: String,
}

/// Actions that belong together, as the list of keys shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: &'static str,
    /// The keys of each action and its name, as text.
    pub actions: Vec<(String, String)>,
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
            (KeyCode::Char('H'), Action::History),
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
            (KeyCode::Char('/'), Action::Search),
            (KeyCode::Char('?'), Action::Help),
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
        assert_eq!(press(KeyCode::Char('?'), shift), Some(Action::Help));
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

    const CONTROL: KeyModifiers = KeyModifiers::CONTROL;
    const ALT: KeyModifiers = KeyModifiers::ALT;
    const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

    #[test]
    fn a_key_is_written_as_its_modifiers_and_a_character_or_a_name() {
        for (text, modifiers, code) in [
            ("n", KeyModifiers::NONE, KeyCode::Char('n')),
            ("G", KeyModifiers::NONE, KeyCode::Char('G')),
            ("日", KeyModifiers::NONE, KeyCode::Char('日')),
            ("+", KeyModifiers::NONE, KeyCode::Char('+')),
            ("up", KeyModifiers::NONE, KeyCode::Up),
            ("down", KeyModifiers::NONE, KeyCode::Down),
            ("left", KeyModifiers::NONE, KeyCode::Left),
            ("right", KeyModifiers::NONE, KeyCode::Right),
            ("enter", KeyModifiers::NONE, KeyCode::Enter),
            ("esc", KeyModifiers::NONE, KeyCode::Esc),
            ("tab", KeyModifiers::NONE, KeyCode::Tab),
            ("space", KeyModifiers::NONE, KeyCode::Char(' ')),
            ("backspace", KeyModifiers::NONE, KeyCode::Backspace),
            ("pageup", KeyModifiers::NONE, KeyCode::PageUp),
            ("pagedown", KeyModifiers::NONE, KeyCode::PageDown),
            ("ctrl+n", CONTROL, KeyCode::Char('n')),
            ("alt+n", ALT, KeyCode::Char('n')),
            ("alt+N", ALT, KeyCode::Char('N')),
            ("alt++", ALT, KeyCode::Char('+')),
            ("alt+space", ALT, KeyCode::Char(' ')),
            ("alt+enter", ALT, KeyCode::Enter),
            ("shift+up", SHIFT, KeyCode::Up),
            ("ctrl+pagedown", CONTROL, KeyCode::PageDown),
            ("ctrl+alt+n", CONTROL | ALT, KeyCode::Char('n')),
            ("alt+ctrl+n", CONTROL | ALT, KeyCode::Char('n')),
            ("shift+alt+ctrl+left", CONTROL | ALT | SHIFT, KeyCode::Left),
            // The terminal's parser has a key of its own for this one.
            ("shift+tab", KeyModifiers::NONE, KeyCode::BackTab),
        ] {
            assert_eq!(text.parse(), Ok(Key { modifiers, code }), "{text}");
        }
    }

    #[test]
    fn every_key_has_one_notation_and_no_other_text_is_a_key() {
        for text in [
            "",
            "jj",
            "home",
            "f1",
            "escape",
            "return",
            "Down",
            "Ctrl+n",
            "control+n",
            "ctrl-n",
            "ctrl",
            "ctrl+",
            "+ctrl",
            "n+ctrl",
            "ctrl+ctrl+n",
            "ctrl+alt+ctrl+n",
            "ctrl+ n",
            " n",
        ] {
            let unknown = Err(KeyError::Unknown(text.into()));
            assert_eq!(text.parse::<Key>(), unknown, "{text:?}");
        }
    }

    #[test]
    fn a_key_is_written_back_as_the_file_has_it() {
        for text in [
            "n",
            "G",
            "日",
            "+",
            "up",
            "down",
            "left",
            "right",
            "enter",
            "esc",
            "tab",
            "space",
            "backspace",
            "pageup",
            "pagedown",
            "ctrl+n",
            "alt+N",
            "ctrl+alt+n",
            "shift+tab",
            "ctrl+alt+shift+left",
        ] {
            let key: Key = text.parse().unwrap();
            assert_eq!(key.to_string(), text);
        }
        let key: Key = "shift+alt+ctrl+left".parse().unwrap();
        assert_eq!(key.to_string(), "ctrl+alt+shift+left", "the order is fixed");
    }

    #[test]
    fn a_key_that_is_another_one_in_a_terminal_is_refused_with_its_name() {
        for (text, key) in [
            ("ctrl+j", "enter"),
            ("ctrl+m", "enter"),
            ("ctrl+i", "tab"),
            ("ctrl+[", "esc"),
            ("ctrl+N", "ctrl+n"),
            ("ctrl+shift+n", "ctrl+n"),
            ("ctrl+alt+j", "alt+enter"),
            ("ctrl+backspace", "ctrl+h"),
            ("ctrl+enter", "enter"),
            ("ctrl+shift+tab", "shift+tab"),
            ("shift+g", "G"),
            ("shift+G", "G"),
            ("alt+shift+g", "alt+G"),
            ("shift+enter", "enter"),
            ("shift+space", "space"),
            // These have a name, so that no key has two notations.
            (" ", "space"),
            ("alt+ ", "alt+space"),
            ("\t", "tab"),
            ("\n", "enter"),
        ] {
            let same = KeyError::Same {
                written: text.into(),
                key: key.parse().unwrap(),
            };
            assert_eq!(text.parse::<Key>(), Err(same), "{text:?}");
        }
    }

    /// Copied from the footer or from the README, `↑` would be a character that no keyboard types.
    #[test]
    fn the_way_the_footer_writes_a_key_is_refused_with_its_name() {
        for (text, name) in [
            ("↑", "up"),
            ("↓", "down"),
            ("←", "left"),
            ("→", "right"),
            ("shift+↑", "shift+up"),
            ("Enter", "enter"),
            ("Esc", "esc"),
            ("PageDown", "pagedown"),
        ] {
            let label = KeyError::Label {
                written: text.into(),
                key: name.parse().unwrap(),
            };
            assert_eq!(text.parse::<Key>(), Err(label), "{text}");
        }
    }

    /// Which one it types depends on the keyboard, so hiroen cannot name it.
    #[test]
    fn shift_with_a_sign_is_refused_in_favor_of_what_it_types() {
        for text in ["shift+1", "shift+/", "shift+?", "alt+shift+1"] {
            let shifted = Err(KeyError::Shifted(text.into()));
            assert_eq!(text.parse::<Key>(), shifted, "{text}");
        }
    }

    #[test]
    fn a_key_that_does_not_arrive_as_one_key_is_refused() {
        for text in [
            "alt+[",
            "alt+]",
            "alt+O",
            "alt+P",
            "alt+esc",
            "alt+shift+tab",
            "ctrl+space",
            "ctrl+]",
            "ctrl+\\",
            "ctrl+1",
            "ctrl+/",
            "ctrl++",
            "ctrl+日",
            "\0",
            "\u{85}",
        ] {
            let unreadable = Err(KeyError::Unreadable(text.into()));
            assert_eq!(text.parse::<Key>(), unreadable, "{text:?}");
        }
    }

    #[test]
    fn control_c_cannot_be_set_in_any_notation() {
        for text in ["ctrl+c", "ctrl+C", "ctrl+shift+c"] {
            assert_eq!(text.parse::<Key>(), Err(KeyError::AlwaysCloses), "{text}");
        }
    }

    #[test]
    fn the_standard_keys_pass_the_check_of_the_file() {
        let bindings = Keys::default().0;
        assert_eq!(bindings.len(), 17);
        for key in bindings.iter().flat_map(|binding| &binding.keys) {
            assert_eq!(key.to_string().parse(), Ok(*key), "{key}");
        }
    }

    /// The standard keys with these changes, as a file makes them.
    fn with(changes: &[(&str, &[&str])]) -> Keys {
        let mut keys = Keys::default();
        for (name, texts) in changes {
            let own: Vec<Key> = texts.iter().map(|text| text.parse().unwrap()).collect();
            keys.bind(Keys::action_named(name).unwrap(), &own);
        }
        keys
    }

    /// The footer of the first page and of one that was opened from it.
    fn footer(changes: &[(&str, &[&str])]) -> [String; 2] {
        let hints = with(changes).hints();
        [hints.first_page, hints.nested]
    }

    #[test]
    fn the_footer_writes_a_key_as_the_readme_does() {
        for (text, label) in [
            ("up", "↑"),
            ("down", "↓"),
            ("left", "←"),
            ("right", "→"),
            ("enter", "Enter"),
            ("esc", "Esc"),
            ("tab", "Tab"),
            ("shift+tab", "Shift-Tab"),
            ("space", "Space"),
            ("backspace", "Backspace"),
            ("pageup", "PageUp"),
            ("pagedown", "PageDown"),
            ("ctrl+n", "Ctrl-N"),
            ("alt+n", "Alt-n"),
            ("alt+N", "Alt-N"),
            ("ctrl+alt+n", "Ctrl-Alt-N"),
            ("shift+up", "Shift-↑"),
            ("G", "G"),
            ("日", "日"),
        ] {
            let [first_page, _] = footer(&[("copy", &[text])]);
            let copy = format!("   {label} copy");
            assert!(first_page.contains(&copy), "{text}: {first_page}");
        }
    }

    #[test]
    fn the_footer_shows_the_first_key_of_each_action() {
        let rest = "   → open   / search   ? keys   y copy   Esc close";
        for (up, down, select) in [
            (
                &["ctrl+p", "up"][..],
                &["ctrl+n", "down"][..],
                "Ctrl-P Ctrl-N",
            ),
            (&["k", "up"], &["j", "down"], "kj"),
            (&["up"], &["space"], "↑ Space"),
            (&[], &["down"], "↓"),
            (&["pageup"], &[], "PageUp"),
        ] {
            let [first_page, _] = footer(&[("page_up", &[]), ("up", up), ("down", down)]);
            assert_eq!(first_page, format!("{select} select{rest}"));
        }
    }

    #[test]
    fn the_footer_leaves_out_what_has_no_key_and_always_says_how_to_close() {
        let standard = footer(&[]);
        assert_eq!(
            standard,
            [
                "↑↓ select   → open   / search   ? keys   y copy   Esc close",
                "↑↓ select   → open   ← back   / search   ? keys   y copy   q close",
            ]
        );
        assert_eq!(
            footer(&[("up", &[]), ("down", &[]), ("open", &[]), ("copy", &[])]),
            [
                "/ search   ? keys   Esc close",
                "← back   / search   ? keys   q close"
            ]
        );
        // The key that also closes goes back too.
        assert_eq!(
            footer(&[("back", &[]), ("help", &[])]),
            [
                "↑↓ select   → open   / search   y copy   Esc close",
                "↑↓ select   → open   Esc back   / search   y copy   q close",
            ]
        );
        assert_eq!(
            footer(&[("back_or_close", &[]), ("close", &["x"])]),
            [
                "↑↓ select   → open   / search   ? keys   y copy   x close",
                "↑↓ select   → open   ← back   / search   ? keys   y copy   x close",
            ]
        );
        assert_eq!(
            footer(&[("back", &[]), ("back_or_close", &[]), ("close", &[])]),
            ["↑↓ select   → open   / search   ? keys   y copy   Ctrl-C close"; 2]
        );
    }

    #[test]
    fn the_footer_names_the_key_that_the_list_of_keys_has() {
        for (help, hint) in [("ctrl+k", "Ctrl-K keys"), ("tab", "Tab keys")] {
            assert_eq!(
                footer(&[("help", &[help, "?"])]),
                [
                    format!("↑↓ select   → open   / search   {hint}   y copy   Esc close"),
                    format!("↑↓ select   → open   ← back   / search   {hint}   y copy   q close"),
                ]
            );
        }
        // Another action has its only key now.
        assert_eq!(
            footer(&[("copy", &["?"])]),
            [
                "↑↓ select   → open   / search   ? copy   Esc close",
                "↑↓ select   → open   ← back   / search   ? copy   q close",
            ]
        );
        // It has taken the only key of `close`.
        assert_eq!(
            footer(&[("help", &["q"])]),
            [
                "↑↓ select   → open   / search   q keys   y copy   Esc close",
                "↑↓ select   → open   ← back   / search   q keys   y copy   Ctrl-C close",
            ]
        );
    }

    /// A diff has nothing to find, and while a person types, a letter is no key.
    #[test]
    fn the_footer_of_a_diff_has_no_search_and_that_of_a_search_no_letters() {
        let hints = Keys::default().hints();
        assert_eq!(
            hints.diff,
            "↑↓ select   → open   ← back   H history   ? keys   y copy   q close"
        );
        for (own, expected) in [
            (
                &["ctrl+f", "H"][..],
                "↑↓ select   → open   ← back   Ctrl-F history   ? keys   y copy   q close",
            ),
            (
                &[],
                "↑↓ select   → open   ← back   ? keys   y copy   q close",
            ),
        ] {
            assert_eq!(with(&[("history", own)]).hints().diff, expected);
        }
        assert_eq!(
            hints.typing,
            "type to narrow   ↑↓ select   → open   Tab next section   Esc clear"
        );
    }

    /// Each action has its first key that is no text and that the search does not take itself.
    #[test]
    fn the_footer_of_a_search_names_only_keys_that_work_while_a_person_types() {
        for (changes, expected) in [
            (
                &[("up", &["k", "ctrl+p"][..]), ("down", &["j", "down"])][..],
                "type to narrow   Ctrl-P ↓ select   → open   Tab next section   Esc clear",
            ),
            (
                &[("up", &["k"]), ("down", &["j"]), ("open", &["l", "alt+o"])],
                "type to narrow   Alt-o open   Tab next section   Esc clear",
            ),
            (
                &[
                    ("open", &["backspace", "space"]),
                    ("next_section", &["esc", "n"]),
                ],
                "type to narrow   ↑↓ select   Esc clear",
            ),
        ] {
            assert_eq!(with(changes).hints().typing, expected);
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
