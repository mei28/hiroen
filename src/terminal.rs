//! The terminal itself: its colors, the clipboard, entering and leaving.

pub mod input;

use std::{
    fs::File,
    io::{self, BufWriter, ErrorKind, Read, Write},
    panic, process,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use ratatui::{
    backend::{Backend, CrosstermBackend},
    buffer::Buffer,
    layout::{Position, Rect},
};
use rustix::termios::{OptionalActions, Termios, tcgetattr, tcgetwinsize, tcsetattr};

use crate::{app::View, theme::Theme, ui};

/// The other screen, no cursor, and the mouse's buttons and wheel in SGR form. crossterm would
/// ask for every movement of the mouse too, and each one would wake hiroen up.
const ENTER: &str = "\x1b[?1049h\x1b[2J\x1b[?25l\x1b[?1000h\x1b[?1006h";
const LEAVE: &str = "\x1b[?2026l\x1b[?2004l\x1b[?1006l\x1b[?1000l\x1b[0m\x1b[?25h\x1b[?1049l";

/// The terminal puts a mark before and after a text that is pasted, or stops doing so.
const MARK_PASTES: &str = "\x1b[?2004h";
const LEAVE_PASTES: &str = "\x1b[?2004l";

/// The terminal shows what is between these two at once.
const FRAME_START: &str = "\x1b[?2026h";
const FRAME_END: &str = "\x1b[?2026l";

/// The terminal while hiroen has it. Dropping it gives the terminal back.
///
/// It does the little it needs of `ratatui::Terminal`, which would get in the way twice. That
/// one asks crossterm for the size, and crossterm starts `tput` when the terminal does not
/// tell. When the terminal is gone it panics on being dropped, because it cannot report it.
pub struct Screen {
    tty: File,
    before: Termios,
    backend: CrosstermBackend<BufWriter<File>>,
    /// The last frame, so that the next one writes only what differs.
    shown: Buffer,
    /// While a search is shown. Elsewhere a paste is keys, as it is without the marks.
    marks_pastes: bool,
    is_left: bool,
}

impl Screen {
    pub fn enter(tty: File) -> io::Result<Self> {
        let before = tcgetattr(&tty)?;
        let mut screen = Self {
            backend: CrosstermBackend::new(BufWriter::new(tty.try_clone()?)),
            shown: Buffer::empty(area(&tty)?),
            before: before.clone(),
            tty,
            marks_pastes: false,
            is_left: false,
        };
        let mut raw = before;
        raw.make_raw();
        tcsetattr(&screen.tty, OptionalActions::Now, &raw)?;
        screen.write(ENTER)?;
        Ok(screen)
    }

    /// Makes a panic in any thread give the terminal back, say what happened and end hiroen.
    pub fn restore_on_panic(&self) -> io::Result<()> {
        let tty = self.tty.try_clone()?;
        let before = self.before.clone();
        let report = panic::take_hook();
        panic::set_hook(Box::new(move |panic| {
            // The panic is what matters now, and its message follows either way.
            let _ = restore(&tty, &before);
            report(panic);
            process::exit(101);
        }));
        Ok(())
    }

    pub fn area(&self) -> Rect {
        self.shown.area
    }

    /// Takes over the present size of the terminal.
    pub fn fit(&mut self) -> io::Result<Rect> {
        let area = area(&self.tty)?;
        if area != self.shown.area {
            self.shown = Buffer::empty(area);
            self.write("\x1b[0m\x1b[2J")?;
        }
        Ok(area)
    }

    pub fn draw(&mut self, view: &View, theme: &Theme) -> io::Result<()> {
        let takes_text = view.search.is_some();
        if takes_text != self.marks_pastes {
            self.marks_pastes = takes_text;
            self.write(if takes_text {
                MARK_PASTES
            } else {
                LEAVE_PASTES
            })?;
        }
        let mut next = Buffer::empty(self.shown.area);
        ui::draw(&mut next, view, theme);
        let changes = self.shown.diff(&next);
        if !changes.is_empty() {
            self.backend.write_all(FRAME_START.as_bytes())?;
            self.backend.draw(changes.into_iter())?;
            // Drawing has moved the cursor, which is hidden but not without a meaning.
            let place = |Position { x, y }| format!("\x1b[{};{}H", y + 1, x + 1);
            let cursor = ui::cursor(next.area, view).map(place).unwrap_or_default();
            self.write(&format!("{cursor}{FRAME_END}"))?;
        }
        self.shown = next;
        Ok(())
    }

    /// Asks for the 16 colors, the foreground and the background. DA1 comes last: a terminal
    /// that knows none of the others still answers it, which ends the wait.
    pub fn ask_for_colors(&mut self) -> io::Result<()> {
        let ansi: String = (0..16)
            .map(|index| format!("\x1b]4;{index};?\x1b\\"))
            .collect();
        self.write(&format!("{ansi}\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b[c"))
    }

    /// Puts `text` on the clipboard of the terminal, which may be on another machine.
    pub fn copy(&mut self, text: &str) -> io::Result<()> {
        let encoded = BASE64_STANDARD.encode(text);
        self.write(&format!("\x1b]52;c;{encoded}\x1b\\"))
    }

    pub fn reader(&self) -> io::Result<Reader> {
        Ok(Reader(self.tty.try_clone()?))
    }

    pub fn leave(mut self) -> io::Result<()> {
        self.is_left = true;
        restore(&self.tty, &self.before)
    }

    fn write(&mut self, text: &str) -> io::Result<()> {
        self.backend.write_all(text.as_bytes())?;
        Write::flush(&mut self.backend)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if !self.is_left {
            // Something else has failed, often the terminal itself, and that error is reported.
            let _ = restore(&self.tty, &self.before);
        }
    }
}

fn restore(mut tty: &File, before: &Termios) -> io::Result<()> {
    let written = tty.write_all(LEAVE.as_bytes());
    tcsetattr(tty, OptionalActions::Now, before)?;
    written
}

fn area(tty: &File) -> io::Result<Rect> {
    let size = tcgetwinsize(tty)?;
    Ok(Rect::new(0, 0, size.ws_col, size.ws_row))
}

/// The input side of the terminal, for a thread of its own.
pub struct Reader(File);

impl Reader {
    /// Blocks until there is input. An error means that the terminal is gone.
    pub fn read(&mut self) -> io::Result<Vec<u8>> {
        let mut buffer = [0; 4096];
        loop {
            match self.0.read(&mut buffer) {
                Ok(0) => {
                    return Err(io::Error::new(
                        ErrorKind::UnexpectedEof,
                        "the terminal was closed",
                    ));
                }
                Ok(length) => return Ok(buffer[..length].to_vec()),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}
