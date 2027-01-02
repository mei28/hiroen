//! The event loop on a real pseudo terminal, with git's answers made by hand.

mod by_hand;

use std::{
    fs::File,
    io::{self, Read, Write},
    num::NonZeroU16,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use by_hand::World;
use hiroen::{
    model::Query,
    run::{Setup, run},
    terminal::Screen,
};
use portable_pty::{MasterPty, PtySize, native_pty_system};

const COLORS: &[u8] = b"\x1b]4;1;rgb:e8e8/5353/4f4f\x1b\\\x1b]4;2;rgb:8d8d/baba/7474\x1b\\\
    \x1b]4;3;rgb:d9d9/a9a9/3c3c\x1b\\\x1b]10;rgb:f2f2/e6e6/c8c8\x1b\\\
    \x1b]11;rgb:1a1a/1a1a/1a1a\x1b\\";
const ATTRIBUTES: &[u8] = b"\x1b[?62;22c";

/// hiroen on one side of a pseudo terminal, the test on the other.
struct Terminal {
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<Box<dyn Write + Send>>,
    output: Arc<Mutex<Vec<u8>>>,
    tty: File,
    asked: Arc<AtomicUsize>,
    is_closing: Arc<AtomicBool>,
    hiroen: Option<JoinHandle<io::Result<()>>>,
}

impl Terminal {
    fn start(shows_rgb: bool) -> Self {
        let size = PtySize {
            rows: 34,
            cols: 100,
            ..PtySize::default()
        };
        let pty = native_pty_system().openpty(size).unwrap();
        let name = pty.master.tty_name().unwrap();
        let tty = File::options().read(true).write(true).open(name).unwrap();
        drop(pty.slave);

        let output = Arc::new(Mutex::new(vec![]));
        let mut reader = pty.master.try_clone_reader().unwrap();
        let sink = Arc::clone(&output);
        let is_closing = Arc::new(AtomicBool::new(false));
        let closing = Arc::clone(&is_closing);
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(length @ 1..) = reader.read(&mut buffer)
                && !closing.load(Ordering::Relaxed)
            {
                sink.lock().unwrap().extend_from_slice(&buffer[..length]);
            }
        });

        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let hiroen_tty = tty.try_clone().unwrap();
        let hiroen = thread::spawn(move || {
            let world = World::new();
            let setup = Setup {
                repository: world.repository.into(),
                home: Some("/home/mei".into()),
                shows_rgb,
            };
            run(Screen::enter(hiroen_tty)?, setup, move |query: &Query| {
                counter.fetch_add(1, Ordering::Relaxed);
                world.answer(query)
            })
        });
        Self {
            writer: Some(pty.master.take_writer().unwrap()),
            master: Some(pty.master),
            output,
            tty,
            asked,
            is_closing,
            hiroen: Some(hiroen),
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        let writer = self.writer.as_mut().unwrap();
        writer.write_all(bytes).unwrap();
        writer.flush().unwrap();
    }

    fn output(&self) -> Vec<u8> {
        self.output.lock().unwrap().clone()
    }

    fn screen(&self) -> vt100::Parser {
        let mut parser = blank_screen(34, 100);
        parser.process(&self.output());
        parser
    }

    fn text(&self) -> String {
        self.screen().screen().contents()
    }

    fn wait_until(&self, what: &str, is_true: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !is_true(self) {
            // None once the test has waited for the end itself.
            let has_ended = self.hiroen.as_ref().is_some_and(JoinHandle::is_finished);
            assert!(!has_ended, "hiroen ended before {what}");
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{what} did not happen. The screen:\n{}",
                self.text()
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn selected(&self) -> String {
        let text = self.text();
        let line = text.lines().find(|line| line.starts_with('▎'));
        line.unwrap_or_default().to_owned()
    }

    /// Closes the outer side. The thread that reads there has a handle of its own, and the
    /// frame after a key wakes it up to let go.
    fn hang_up(&mut self) {
        self.is_closing.store(true, Ordering::Relaxed);
        self.send(b"j");
        self.writer = None;
        self.master = None;
    }

    fn end(&mut self) -> io::Result<()> {
        let hiroen = self.hiroen.take().unwrap();
        let start = Instant::now();
        while !hiroen.is_finished() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "hiroen does not end"
            );
            thread::sleep(Duration::from_millis(5));
        }
        hiroen.join().unwrap()
    }
}

fn blank_screen(rows: u16, columns: u16) -> vt100::Parser {
    let size = |number| NonZeroU16::new(number).unwrap();
    vt100::Parser::new(size(rows), size(columns), 0)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|part| part == needle)
}

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|part| *part == needle)
        .count()
}

#[test]
fn the_first_frame_has_the_colors_and_the_keys_typed_before_them() {
    let mut terminal = Terminal::start(true);
    terminal.wait_until("the question about colors", |t| {
        contains(&t.output(), b"\x1b]11;?") && contains(&t.output(), b"\x1b[c")
    });
    terminal.send(b"jj");
    terminal.send(COLORS);
    assert!(!terminal.text().contains("CHANGES"), "nothing is drawn yet");
    terminal.send(ATTRIBUTES);
    terminal.wait_until("the overview", |t| t.selected().contains("explorer.lua"));
    let screen = terminal.screen();
    let cell = screen.screen().cell(5, 40).unwrap();
    assert!(
        matches!(cell.bgcolor(), vt100::Color::Rgb(..)),
        "{:?}",
        cell.bgcolor()
    );
    terminal.send(b"q");
    terminal.end().unwrap();
}

#[test]
fn a_terminal_that_does_not_answer_gets_reverse_video_and_colors_when_they_come() {
    let mut terminal = Terminal::start(true);
    let start = Instant::now();
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    assert!(
        start.elapsed() > Duration::from_millis(150),
        "it waited for the colors"
    );
    assert!(terminal.screen().screen().cell(3, 40).unwrap().inverse());
    terminal.send(COLORS);
    terminal.wait_until("the blended selection", |t| {
        let screen = t.screen();
        let cell = screen.screen().cell(3, 40).unwrap();
        matches!(cell.bgcolor(), vt100::Color::Rgb(..)) && !cell.inverse()
    });
    assert!(
        terminal.selected().contains("rex-explorer-float.patch"),
        "no key was pressed"
    );
    terminal.send(b"\x1b");
    terminal.end().unwrap();
}

#[test]
fn without_rgb_no_color_is_asked_for() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    assert!(!contains(&terminal.output(), b"\x1b]11;?"));
    terminal.send(b"\x03");
    terminal.end().unwrap();
}

#[test]
fn quitting_gives_the_terminal_back_as_it_was() {
    let tty_state = |tty: &File| {
        let state = rustix::termios::tcgetattr(tty).unwrap();
        (
            state.input_modes,
            state.output_modes,
            state.local_modes,
            state.control_modes,
        )
    };
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    let raw = tty_state(&terminal.tty);
    assert!(terminal.screen().screen().alternate_screen());
    terminal.send(b"q");
    terminal.end().unwrap();
    let after = tty_state(&terminal.tty);
    assert_ne!(raw, after);
    assert!(
        after
            .2
            .contains(rustix::termios::LocalModes::ECHO | rustix::termios::LocalModes::ICANON)
    );
    terminal.wait_until("the end of the alternate screen", |t| {
        !t.screen().screen().alternate_screen()
    });
    let screen = terminal.screen();
    let screen = screen.screen();
    assert!(!screen.hide_cursor());
    assert_eq!(screen.mouse_protocol_mode(), vt100::MouseProtocolMode::None);
}

#[test]
fn hiroen_ends_when_the_terminal_goes_away() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.hang_up();
    assert!(terminal.end().is_err());
}

#[test]
fn held_keys_do_not_queue_up_frames() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    let before = count(&terminal.output(), b"\x1b[?2026h");
    terminal.send(&b"\x1b[B".repeat(3000));
    terminal.send(b"\x1b[A");
    terminal.wait_until("the last key", |t| t.selected().contains("i12-yazi-float"));
    let frames = count(&terminal.output(), b"\x1b[?2026h") - before;
    assert!(frames < 300, "{frames} frames for 3001 keys");
    assert_eq!(
        terminal.asked.load(Ordering::Relaxed),
        1,
        "moving asks git nothing"
    );
    terminal.send(b"q");
    terminal.end().unwrap();
}

/// A busy machine can cut a run of held keys anywhere and bring the rest late.
#[test]
fn held_arrow_keys_that_are_cut_in_two_are_not_escape() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.send(b"\x1b[B\x1b[B\x1b");
    thread::sleep(Duration::from_millis(100));
    terminal.send(b"[B");
    terminal.wait_until("the fourth row", |t| t.selected().contains("float.lua"));
    terminal.send(b"q");
    terminal.end().unwrap();
}

#[test]
fn escape_right_after_another_key_still_leaves() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.send(b"j\x1b");
    terminal.end().unwrap();
}

#[test]
fn an_arrow_key_that_arrives_in_two_parts_is_not_escape() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.send(b"\x1b");
    thread::sleep(Duration::from_millis(2));
    terminal.send(b"[B");
    terminal.wait_until("the second row", |t| {
        t.selected().contains("rex-explorer.nix")
    });
    terminal.send(b"\x1b");
    terminal.end().unwrap();
}

#[test]
fn y_puts_the_path_on_the_clipboard_through_the_terminal() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.send(b"jjjjy");
    // printf docs/rex.md | base64
    terminal.wait_until("the copy", |t| {
        contains(&t.output(), b"\x1b]52;c;ZG9jcy9yZXgubWQ=\x1b\\")
    });
    terminal.wait_until("the toast", |t| t.text().contains("Copied docs/rex.md"));
    terminal.wait_until("the end of the toast", |t| t.text().contains("Esc close"));
    terminal.send(b"q");
    terminal.end().unwrap();
}

#[test]
fn a_new_window_size_is_used_at_once() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("Esc close"));
    let size = PtySize {
        rows: 12,
        cols: 60,
        ..PtySize::default()
    };
    terminal.master.as_ref().unwrap().resize(size).unwrap();
    // The signal goes to the foreground process of the terminal, which is not this test.
    signal_hook::low_level::raise(signal_hook::consts::SIGWINCH).unwrap();
    terminal.wait_until("the footer on the new last line", |t| {
        let mut parser = blank_screen(12, 60);
        parser.process(&t.output());
        let lines = parser.screen().contents();
        lines
            .lines()
            .nth(11)
            .is_some_and(|line| line.contains("? keys"))
    });
    terminal.send(b"q");
    terminal.end().unwrap();
}

/// `j`, `q`, `g`, `?`, `/` and the space are keys everywhere else.
#[test]
fn letters_are_text_while_a_person_types_and_other_keys_do_their_work() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.send(b"/");
    terminal.wait_until("the search", |t| t.text().contains("Search █"));
    terminal.send(b"jqg?/ y");
    terminal.wait_until("the text", |t| t.text().contains("Search jqg?/ y█"));
    terminal.wait_until("no match", |t| t.text().contains("Nothing matches"));
    terminal.send(&b"\x7f".repeat(9));
    terminal.wait_until("the empty search", |t| t.text().contains("Search █"));
    terminal.send(b"rex");
    terminal.wait_until("the matches", |t| t.text().contains("FILES 6"));
    terminal.send(b"\x1b[B");
    terminal.wait_until("the second file", |t| {
        t.selected().contains("rex-explorer.nix")
    });
    terminal.send(b"\t");
    terminal.wait_until("the first commit", |t| t.selected().contains("c710ad5"));
    terminal.send(b"\r");
    terminal.wait_until("its page", |t| t.text().contains("› COMMIT  c710ad5"));
    terminal.send(b"\x1b[D");
    terminal.wait_until("the search again", |t| {
        t.text().contains("Search rex█") && t.selected().contains("c710ad5")
    });
    terminal.send(b"\x1b");
    terminal.wait_until("the overview again", |t| {
        t.text().contains("CHANGES 6") && t.selected().contains("c710ad5")
    });
    terminal.send(b"/\x03");
    terminal.end().unwrap();
}

/// The line break would open the first match, and the tab would go to the next section.
#[test]
fn a_pasted_text_is_text_with_its_line_breaks_and_tabs() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.send(b"/");
    terminal.wait_until("the search", |t| t.text().contains("Search █"));
    terminal.send(b"\x1b[200~rex\r\nfl");
    // The rest comes with another read.
    terminal.wait_until("the start", |t| t.text().contains("Search rex  fl█"));
    terminal.send(b"oat\tlua\r\x1b[201~");
    terminal.wait_until("the end", |t| t.text().contains("Search rex  float lua █"));
    terminal.wait_until("the match", |t| t.text().contains("FILES 1"));
    assert_eq!(
        terminal.asked.load(Ordering::Relaxed),
        2,
        "the overview and what the search looks through"
    );
    // After the end, Enter is a key again.
    terminal.send(b"\r");
    terminal.wait_until("the file", |t| {
        t.text().contains("› .config/rex/float.lua") && t.text().contains("COMMITS 3")
    });
    terminal.send(b"q");
    terminal.end().unwrap();
}

#[test]
fn a_paste_that_never_ends_leaves_escape_and_the_keys_after_it() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.send(b"/\x1b[200~rex\r");
    terminal.wait_until("the text", |t| t.text().contains("Search rex █"));
    terminal.send(b"\x1b");
    terminal.wait_until("all rows", |t| t.text().contains("CHANGES 6"));
    // Another search starts without it.
    terminal.send(b"/float.lua");
    terminal.wait_until("the match", |t| t.selected().contains("float.lua"));
    terminal.send(b"\r");
    terminal.wait_until("the file", |t| t.text().contains("COMMITS 3"));
    terminal.send(b"\x1b[D");
    terminal.wait_until("the search", |t| t.text().contains("Search float.lua█"));
    terminal.send(b"\x1b[200~x\x03");
    terminal.end().unwrap();
}

/// hiroen has not asked for the marks then, and a terminal sends none. If they come anyway, what is
/// between them is keys, as it always was.
#[test]
fn a_paste_without_a_search_is_keys() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.send(b"\x1b[200~jj\r");
    terminal.wait_until("the diff", |t| {
        t.text().contains("› .config/rex/explorer.lua") && t.text().contains("@@ 9")
    });
    assert!(!contains(&terminal.output(), b"\x1b[?2004"));
    terminal.send(b"q");
    terminal.end().unwrap();
}

#[test]
fn the_terminal_marks_a_paste_only_while_a_search_is_shown() {
    let mut terminal = Terminal::start(false);
    let marks = |terminal: &Terminal| terminal.screen().screen().bracketed_paste();
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    assert!(!marks(&terminal));
    terminal.send(b"/rex");
    terminal.wait_until("the matches", |t| t.text().contains("FILES 6"));
    assert!(marks(&terminal));
    terminal.send(b"\r");
    terminal.wait_until("the file", |t| t.text().contains("COMMITS 3"));
    assert!(!marks(&terminal), "a page without a search");
    terminal.send(b"\x1b[D");
    terminal.wait_until("the search", |t| t.text().contains("FILES 6"));
    assert!(marks(&terminal));
    terminal.send(b"\x1b");
    terminal.wait_until("all rows", |t| t.text().contains("CHANGES 6"));
    assert!(!marks(&terminal), "after the search");
    terminal.send(b"/");
    terminal.wait_until("another search", |t| t.text().contains("Search █"));
    assert!(marks(&terminal));
    terminal.send(b"\x03");
    terminal.end().unwrap();
    terminal.wait_until("the end of the alternate screen", |t| {
        !t.screen().screen().alternate_screen()
    });
    assert!(!marks(&terminal), "after hiroen");
}

/// An input method shows there what it is still composing.
#[test]
fn the_hidden_cursor_stands_where_the_text_of_a_search_ends() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    // The last text is longer than the line, whose last column within the margin is 97.
    let long = "x".repeat(200);
    for (typed, text, column) in [
        ("/", "  dotfiles   Search █", 20),
        ("rex ", "  dotfiles   Search rex █", 24),
        ("広縁", "  dotfiles   Search rex 広縁█", 28),
        ("\x7f", "  dotfiles   Search rex 広█", 26),
        (&long, "  dotfiles   Search …x", 97),
    ] {
        terminal.send(typed.as_bytes());
        // The place comes last in a frame, so a read can end between the text and it.
        terminal.wait_until(&format!("the cursor behind {text}"), |t| {
            let screen = t.screen();
            let screen = screen.screen();
            screen.contents().contains(text) && screen.cursor_position() == (0, column)
        });
        assert!(terminal.screen().screen().hide_cursor());
    }
    terminal.send(b"\x03");
    terminal.end().unwrap();
}

#[test]
fn right_opens_a_diff_and_left_returns() {
    let mut terminal = Terminal::start(false);
    terminal.wait_until("the overview", |t| t.text().contains("CHANGES 6"));
    terminal.send(b"\x1b[B\x1b[B\x1b[C");
    terminal.wait_until("the diff", |t| t.text().contains("@@ 9 fn paint("));
    assert!(
        terminal
            .text()
            .contains("dotfiles › .config/rex/explorer.lua")
    );
    terminal.send(b"\x1b[D");
    terminal.wait_until("the overview again", |t| {
        t.selected().contains("explorer.lua")
    });
    assert_eq!(
        terminal.asked.load(Ordering::Relaxed),
        2,
        "the overview and the diff"
    );
    terminal.send(b"\x1b");
    terminal.end().unwrap();
}
