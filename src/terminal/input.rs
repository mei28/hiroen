//! Bytes from the terminal to keys, mouse events and answers about its colors.
//!
//! crossterm has such a parser, but `crossterm::event::read` never returns once the terminal is
//! gone: it takes the end of the file for an empty read and reads again, at full speed. It also
//! keeps its parser private, so keys typed while the terminal answers could not be handed to it.

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::theme::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Key(KeyEvent),
    Mouse(MouseEvent),
    /// The answer to OSC 4, 10 or 11.
    Color(Slot, Rgb),
    /// The answer to DA1. Every terminal gives it, and only after the ones to earlier questions.
    Attributes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Ansi(u8),
    Foreground,
    Background,
}

/// Keeps the start of a sequence that a read has cut in two.
#[derive(Default)]
pub struct Parser {
    pending: Vec<u8>,
}

impl Parser {
    /// Takes the result of one read, which may end anywhere.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Input> {
        self.pending.extend_from_slice(bytes);
        let mut inputs = vec![];
        let mut rest = self.pending.as_slice();
        while !rest.is_empty() {
            let Step::Take(length, input) = step(rest) else {
                break;
            };
            inputs.extend(input);
            rest = &rest[length..];
        }
        self.pending = rest.to_vec();
        inputs
    }

    /// An escape has come and nothing after it. It is the Escape key or, when keys arrive
    /// faster than they are read, the start of the next one.
    pub fn has_escape(&self) -> bool {
        self.pending == [ESCAPE]
    }

    /// The Escape key, for when enough time has passed for the rest of a sequence to come.
    pub fn take_escape(&mut self) -> Option<Input> {
        self.has_escape().then(|| {
            self.pending.clear();
            plain(KeyCode::Esc)
        })
    }
}

enum Step {
    /// So many bytes are done. They mean nothing to hiroen when there is no input.
    Take(usize, Option<Input>),
    /// The sequence is not complete.
    Wait,
}

const ESCAPE: u8 = 0x1b;
const BELL: u8 = 0x07;

fn step(bytes: &[u8]) -> Step {
    match bytes {
        [ESCAPE] => Step::Wait,
        [ESCAPE, ESCAPE, ..] => Step::Take(1, Some(plain(KeyCode::Esc))),
        [ESCAPE, b'[', rest @ ..] => control_sequence(rest),
        [ESCAPE, b'O'] => Step::Wait,
        [ESCAPE, b'O', last, ..] => Step::Take(3, function_key("", *last)),
        [ESCAPE, kind @ (b']' | b'P' | b'X' | b'^' | b'_'), rest @ ..] => string(*kind, rest),
        [ESCAPE, rest @ ..] => character(rest, KeyModifiers::ALT, 1),
        _ => character(bytes, KeyModifiers::NONE, 0),
    }
}

fn plain(code: KeyCode) -> Input {
    Input::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// One key that is not a sequence. `before` bytes stand in front of it.
fn character(bytes: &[u8], modifiers: KeyModifiers, before: usize) -> Step {
    const LONGEST_CHARACTER: usize = 4;
    let start = &bytes[..bytes.len().min(LONGEST_CHARACTER)];
    let text = match str::from_utf8(start) {
        Ok(text) => text,
        Err(error) if error.valid_up_to() > 0 => {
            return character(&bytes[..error.valid_up_to()], modifiers, before);
        }
        Err(error) => {
            return match error.error_len() {
                Some(length) => Step::Take(before + length, None),
                None => Step::Wait,
            };
        }
    };
    let Some(character) = text.chars().next() else {
        return Step::Wait;
    };
    let (code, modifiers) = match character {
        '\r' | '\n' => (KeyCode::Enter, modifiers),
        '\t' => (KeyCode::Tab, modifiers),
        '\u{7f}' => (KeyCode::Backspace, modifiers),
        '\u{1}'..='\u{1a}' => {
            let letter = char::from(character as u8 - 1 + b'a');
            (KeyCode::Char(letter), modifiers | KeyModifiers::CONTROL)
        }
        character if character.is_control() => return Step::Take(before + 1, None),
        character => (KeyCode::Char(character), modifiers),
    };
    let input = Input::Key(KeyEvent::new(code, modifiers));
    Step::Take(before + character.len_utf8(), Some(input))
}

/// What follows `ESC [`: parameters, then one byte that says what they are for.
fn control_sequence(rest: &[u8]) -> Step {
    let Some(end) = rest.iter().position(|byte| !(0x20..=0x3f).contains(byte)) else {
        return Step::Wait;
    };
    let last = rest[end];
    if !(0x40..=0x7e).contains(&last) {
        // Not a sequence after all. The byte that shows it starts something new.
        return Step::Take(2 + end, None);
    }
    // The old mouse report has three bytes behind its end, which would count as keys.
    let length = 2 + end + if end == 0 && last == b'M' { 4 } else { 1 };
    if rest.len() + 2 < length {
        return Step::Wait;
    }
    let input = str::from_utf8(&rest[..end]).ok().and_then(|parameters| {
        if let Some(mouse) = parameters.strip_prefix('<') {
            mouse_event(mouse, last)
        } else if parameters.starts_with('?') {
            (last == b'c').then_some(Input::Attributes)
        } else {
            function_key(parameters, last)
        }
    });
    Step::Take(length, input)
}

fn function_key(parameters: &str, last: u8) -> Option<Input> {
    let mut numbers = parameters
        .split(';')
        .map(|number| number.parse::<u8>().ok());
    let number = numbers.next().flatten();
    let modifiers = numbers
        .next()
        .flatten()
        .map_or(KeyModifiers::NONE, modifiers);
    let code = match (last, number) {
        (b'A', _) => KeyCode::Up,
        (b'B', _) => KeyCode::Down,
        (b'C', _) => KeyCode::Right,
        (b'D', _) => KeyCode::Left,
        (b'Z', _) => KeyCode::BackTab,
        (b'~', Some(5)) => KeyCode::PageUp,
        (b'~', Some(6)) => KeyCode::PageDown,
        _ => return None,
    };
    Some(Input::Key(KeyEvent::new(code, modifiers)))
}

/// What each modifier adds to the number that xterm sends, which starts at one.
const MODIFIER_BITS: [(u8, KeyModifiers); 4] = [
    (1, KeyModifiers::SHIFT),
    (2, KeyModifiers::ALT),
    (4, KeyModifiers::CONTROL),
    (8, KeyModifiers::SUPER),
];

fn modifiers(parameter: u8) -> KeyModifiers {
    let bits = parameter.saturating_sub(1);
    MODIFIER_BITS
        .into_iter()
        .filter(|(bit, _)| bits & bit != 0)
        .map(|(_, modifier)| modifier)
        .collect()
}

fn mouse_event(parameters: &str, last: u8) -> Option<Input> {
    let mut numbers = parameters
        .split(';')
        .map(|number| number.parse::<u16>().ok());
    let (button, column, row) = (numbers.next()??, numbers.next()??, numbers.next()??);
    const HELD_MODIFIERS: u16 = 4 | 8 | 16;
    let kind = match (button & !HELD_MODIFIERS, last) {
        (0, b'M') => MouseEventKind::Down(MouseButton::Left),
        (64, b'M') => MouseEventKind::ScrollUp,
        (65, b'M') => MouseEventKind::ScrollDown,
        _ => return None,
    };
    Some(Input::Mouse(MouseEvent {
        kind,
        column: column.saturating_sub(1),
        row: row.saturating_sub(1),
        modifiers: KeyModifiers::NONE,
    }))
}

/// What follows `ESC ]` and its relatives: text up to a bell or `ESC \`. A key that is pressed
/// before that ends it too, or Alt-] would swallow everything typed after it.
fn string(kind: u8, rest: &[u8]) -> Step {
    let Some(end) = rest.iter().position(|byte| *byte < 0x20) else {
        return Step::Wait;
    };
    let length = match rest[end..] {
        [ESCAPE] => return Step::Wait,
        [ESCAPE, b'\\', ..] => 2 + end + 2,
        [BELL, ..] => 2 + end + 1,
        _ => return Step::Take(2 + end, None),
    };
    let text = str::from_utf8(&rest[..end]).ok();
    Step::Take(length, text.filter(|_| kind == b']').and_then(color))
}

fn color(answer: &str) -> Option<Input> {
    let (slot, color) = answer.rsplit_once(';')?;
    let slot = match slot {
        "10" => Slot::Foreground,
        "11" => Slot::Background,
        _ => Slot::Ansi(
            slot.strip_prefix("4;")?
                .parse()
                .ok()
                .filter(|slot| *slot < 16)?,
        ),
    };
    let (_, channels) = color
        .split_once(':')
        .filter(|(form, _)| form.starts_with("rgb"))?;
    let mut channels = channels.split('/').map(channel);
    let rgb = (channels.next()??, channels.next()??, channels.next()??);
    Some(Input::Color(slot, rgb))
}

/// One to four hexadecimal digits, as a share of the largest number they can hold.
fn channel(digits: &str) -> Option<u8> {
    let largest = 16_u32.checked_pow(u32::try_from(digits.len()).ok()?)? - 1;
    let value = u32::from_str_radix(digits, 16).ok()?;
    u8::try_from(value * 255 / largest).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the bytes mean when nothing follows them.
    fn parse(bytes: &[u8]) -> Vec<Input> {
        let mut parser = Parser::default();
        let mut inputs = parser.feed(bytes);
        inputs.extend(parser.take_escape());
        inputs
    }

    fn key(code: KeyCode) -> Input {
        chord(code, KeyModifiers::NONE)
    }

    fn chord(code: KeyCode, modifiers: KeyModifiers) -> Input {
        Input::Key(KeyEvent::new(code, modifiers))
    }

    #[test]
    fn plain_keys() {
        assert_eq!(
            parse("q日G \r\t".as_bytes()),
            [
                key(KeyCode::Char('q')),
                key(KeyCode::Char('日')),
                key(KeyCode::Char('G')),
                key(KeyCode::Char(' ')),
                key(KeyCode::Enter),
                key(KeyCode::Tab),
            ]
        );
        assert_eq!(
            parse(b"\x03"),
            [chord(KeyCode::Char('c'), KeyModifiers::CONTROL)]
        );
    }

    #[test]
    fn arrows_and_pages_in_both_cursor_modes() {
        assert_eq!(
            parse(b"\x1b[A\x1b[B\x1bOC\x1bOD\x1b[5~\x1b[6~\x1b[Z"),
            [
                key(KeyCode::Up),
                key(KeyCode::Down),
                key(KeyCode::Right),
                key(KeyCode::Left),
                key(KeyCode::PageUp),
                key(KeyCode::PageDown),
                key(KeyCode::BackTab),
            ]
        );
        assert_eq!(
            parse(b"\x1b[1;2A\x1b[1;5B\x1b[6;3~"),
            [
                chord(KeyCode::Up, KeyModifiers::SHIFT),
                chord(KeyCode::Down, KeyModifiers::CONTROL),
                chord(KeyCode::PageDown, KeyModifiers::ALT),
            ]
        );
    }

    #[test]
    fn escape_alone_is_a_key_and_escape_before_a_letter_is_alt() {
        assert_eq!(parse(b"\x1b"), [key(KeyCode::Esc)]);
        assert_eq!(parse(b"\x1b\x1b"), [key(KeyCode::Esc), key(KeyCode::Esc)]);
        assert_eq!(
            parse(b"\x1bq"),
            [chord(KeyCode::Char('q'), KeyModifiers::ALT)]
        );
    }

    #[test]
    fn the_mouse_in_sgr_form() {
        let mouse = |kind| {
            Input::Mouse(MouseEvent {
                kind,
                column: 9,
                row: 4,
                modifiers: KeyModifiers::NONE,
            })
        };
        assert_eq!(
            parse(b"\x1b[<0;10;5M\x1b[<0;10;5m\x1b[<64;10;5M\x1b[<65;10;5M"),
            [
                mouse(MouseEventKind::Down(MouseButton::Left)),
                mouse(MouseEventKind::ScrollUp),
                mouse(MouseEventKind::ScrollDown),
            ]
        );
    }

    /// Recorded in Rex, shortened.
    #[test]
    fn answers_about_colors() {
        assert_eq!(
            parse(
                b"\x1b]4;1;rgb:d6d6/2828/2828\x1b\\\x1b]10;rgb:1a1a/1a1a/1a1a\x07\
                  \x1b]11;rgb:fa/fa/f5\x1b\\\x1b[?62;22c"
            ),
            [
                Input::Color(Slot::Ansi(1), (0xd6, 0x28, 0x28)),
                Input::Color(Slot::Foreground, (0x1a, 0x1a, 0x1a)),
                Input::Color(Slot::Background, (0xfa, 0xfa, 0xf5)),
                Input::Attributes,
            ]
        );
    }

    #[test]
    fn keys_typed_between_the_answers_are_not_lost() {
        assert_eq!(
            parse(b"j\x1b]11;rgb:0000/0000/0000\x1b\\\x1b[B\x1b[?1;2cq"),
            [
                key(KeyCode::Char('j')),
                Input::Color(Slot::Background, (0, 0, 0)),
                key(KeyCode::Down),
                Input::Attributes,
                key(KeyCode::Char('q')),
            ]
        );
    }

    #[test]
    fn an_unknown_sequence_disappears_whole() {
        // Its letters would otherwise quit, copy or reload.
        assert_eq!(
            parse(
                b"\x1b[200~\x1b[?2026;2$y\x1bPq#0;r\x1b\\\x1b]52;c;cXE=\x07\x1b_Gq\x1b\\\x1bOq\
                  \x1b]4;300;rgb:zz/q\x07\x1b[Mqqqj"
            ),
            [key(KeyCode::Char('j'))]
        );
    }

    #[test]
    fn a_sequence_may_arrive_in_pieces() {
        let whole = "\x1b[<0;10;5M日\x1b]11;rgb:fafa/fafa/f5f5\x1b\\\x1b[1;2A".as_bytes();
        let expected = parse(whole);
        assert_eq!(expected.len(), 4);
        for cut in 1..whole.len() {
            let mut parser = Parser::default();
            let mut inputs = parser.feed(&whole[..cut]);
            assert_eq!(
                parser.has_escape(),
                cut < whole.len() && whole[cut - 1] == 0x1b && whole[cut] != b'\\'
            );
            inputs.extend(parser.feed(&whole[cut..]));
            assert_eq!(inputs, expected, "cut at {cut}");
        }
    }

    #[test]
    fn a_sequence_that_never_ends_gives_way_to_the_next_key() {
        let mut parser = Parser::default();
        assert_eq!(
            parser.feed(b"\x1b]"),
            [],
            "Alt-] looks like the start of an answer"
        );
        assert_eq!(parser.feed(b"q"), []);
        assert_eq!(
            parser.feed(b"\x03"),
            [chord(KeyCode::Char('c'), KeyModifiers::CONTROL)]
        );
        assert_eq!(parser.feed(b"q"), [key(KeyCode::Char('q'))]);
        assert_eq!(parser.feed(b"\x1b]\x1b[B"), [key(KeyCode::Down)]);
    }

    #[test]
    fn bytes_that_are_no_text_are_skipped() {
        assert_eq!(
            parse(b"\xff\xc3(\x80q"),
            [key(KeyCode::Char('(')), key(KeyCode::Char('q'))]
        );
    }
}
