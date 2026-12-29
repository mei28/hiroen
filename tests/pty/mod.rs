//! Runs the real hiroen in a pseudo terminal, types keys and reads the screen. The tests and
//! the latency bench share it, and neither uses all of it.
#![allow(dead_code)]

use std::{
    ffi::OsStr,
    io::{Read, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    thread,
    time::{Duration, Instant},
};

use portable_pty::{Child, CommandBuilder, ExitStatus, MasterPty, PtySize, native_pty_system};

pub const COLUMNS: u16 = 120;
pub const ROWS: u16 = 40;
/// Long enough for a loaded machine. A test that waits this long has failed.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// What Rex answers for Shigure Dark: palette, foreground, background, then DA1.
const COLOR_REPLY: &str = "\x1b]4;0;rgb:2a2a/2626/2424\x1b\\\x1b]4;1;rgb:e8e8/5353/4f4f\x1b\\\
\x1b]4;2;rgb:8d8d/baba/7474\x1b\\\x1b]4;3;rgb:d9d9/a9a9/3c3c\x1b\\\x1b]4;4;rgb:6f6f/9898/cfcf\x1b\\\
\x1b]4;5;rgb:d3d3/7f7f/a8a8\x1b\\\x1b]4;6;rgb:6f6f/b2b2/a6a6\x1b\\\x1b]4;7;rgb:d8d8/cccc/b0b0\x1b\\\
\x1b]4;8;rgb:7d7d/7474/6c6c\x1b\\\x1b]4;9;rgb:f2f2/7474/6868\x1b\\\x1b]4;10;rgb:a8a8/d0d0/8f8f\x1b\\\
\x1b]4;11;rgb:ebeb/c2c2/6666\x1b\\\x1b]4;12;rgb:8f8f/b3b3/e0e0\x1b\\\x1b]4;13;rgb:e5e5/9c9c/c0c0\x1b\\\
\x1b]4;14;rgb:8f8f/cfcf/c3c3\x1b\\\x1b]4;15;rgb:fafa/fafa/f5f5\x1b\\\
\x1b]10;rgb:f2f2/e6e6/c8c8\x1b\\\x1b]11;rgb:1a1a/1a1a/1a1a\x1b\\\x1b[?62;22c";

pub mod key {
    pub const UP: &str = "\x1b[A";
    pub const DOWN: &str = "\x1b[B";
    pub const RIGHT: &str = "\x1b[C";
    pub const LEFT: &str = "\x1b[D";
    pub const TAB: &str = "\t";
    pub const BACK_TAB: &str = "\x1b[Z";
    pub const PAGE_UP: &str = "\x1b[5~";
    pub const PAGE_DOWN: &str = "\x1b[6~";
    pub const ESCAPE: &str = "\x1b";
}

pub struct Terminal {
    screen: vt100::Parser,
    output: Receiver<Vec<u8>>,
    /// Every byte hiroen wrote, for what the screen does not keep, such as OSC 52.
    pub written: Vec<u8>,
    answered: bool,
    /// Tells the reading thread to let go of the terminal.
    closing: Arc<AtomicBool>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    master: Option<Box<dyn MasterPty + Send>>,
    pub started: Instant,
}

impl Terminal {
    pub fn open(directory: &Path, environment: &[(&str, &OsStr)]) -> Self {
        let command = CommandBuilder::new(env!("CARGO_BIN_EXE_hiroen"));
        Self::start(command, directory, environment)
    }

    /// Runs hiroen in a shell, which then writes "ended with" and the status and waits for Enter.
    ///
    /// For what hiroen writes last. When the first program of a terminal ends, macOS can drop
    /// output that nobody has read yet. On a loaded machine it did in 25 of 7200 starts.
    pub fn open_in_a_shell(directory: &Path, environment: &[(&str, &OsStr)]) -> Self {
        let script = r#""$0"; printf 'ended with %s' $?; read -r _"#;
        let mut command = CommandBuilder::new("/bin/sh");
        command.args(["-c", script, env!("CARGO_BIN_EXE_hiroen")]);
        Self::start(command, directory, environment)
    }

    fn start(
        mut command: CommandBuilder,
        directory: &Path,
        environment: &[(&str, &OsStr)],
    ) -> Self {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: ROWS,
                cols: COLUMNS,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("a pseudo terminal");
        command.cwd(directory);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        for (name, value) in environment {
            command.env(name, value);
        }
        let mut reader = pair.master.try_clone_reader().expect("a reader");
        let writer = pair.master.take_writer().expect("a writer");
        let started = Instant::now();
        let child = pair.slave.spawn_command(command).expect("hiroen starts");
        drop(pair.slave);
        let (sender, output) = channel();
        let closing = Arc::new(AtomicBool::new(false));
        let is_closing = Arc::clone(&closing);
        thread::spawn(move || {
            let mut buffer = [0; 65536];
            while let Ok(count) = reader.read(&mut buffer) {
                let is_over = count == 0 || is_closing.load(Ordering::Relaxed);
                if is_over || sender.send(buffer[..count].to_vec()).is_err() {
                    break;
                }
            }
        });
        Self {
            screen: vt100::Parser::new(
                ROWS.try_into().expect("rows"),
                COLUMNS.try_into().expect("columns"),
                0,
            ),
            output,
            written: Vec::new(),
            answered: false,
            closing,
            writer,
            child,
            master: Some(pair.master),
            started,
        }
    }

    /// A terminal that says nothing about its colors before [`Self::report_colors`].
    pub fn open_silent(directory: &Path, environment: &[(&str, &OsStr)]) -> Self {
        let mut terminal = Self::open(directory, environment);
        terminal.answered = true;
        terminal
    }

    /// The answer that [`Self::open`] gives when hiroen asks.
    pub fn report_colors(&mut self) {
        self.press(COLOR_REPLY);
    }

    /// Reads output until `ready` accepts the screen. Returns the moment it did.
    pub fn wait_until(&mut self, what: &str, ready: impl Fn(&str) -> bool) -> Instant {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if !self.is_drawing() && ready(&self.text()) {
                return Instant::now();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.output.recv_timeout(left) {
                Ok(bytes) => self.take(&bytes),
                Err(RecvTimeoutError::Timeout) => {
                    panic!(
                        "no {what} within {PATIENCE:?}. The screen:\n{}",
                        self.text()
                    )
                }
                Err(RecvTimeoutError::Disconnected) => {
                    panic!("hiroen ended before {what}. The screen:\n{}", self.text())
                }
            }
        }
    }

    /// In the middle of a frame, which a terminal shows only when it is complete.
    fn is_drawing(&self) -> bool {
        let last = self
            .written
            .windows(8)
            .rfind(|w| w.starts_with(b"\x1b[?2026"));
        last.is_some_and(|mark| mark.ends_with(b"h"))
    }

    pub fn wait_for(&mut self, text: &str) -> Instant {
        self.wait_until(text, |screen| screen.contains(text))
    }

    /// Reads whatever arrives within `time`.
    pub fn settle(&mut self, time: Duration) {
        let deadline = Instant::now() + time;
        while let Ok(bytes) = self
            .output
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            self.take(&bytes);
        }
    }

    fn take(&mut self, bytes: &[u8]) {
        self.screen.process(bytes);
        self.written.extend_from_slice(bytes);
        if !self.answered && self.written.windows(3).any(|w| w == b"\x1b[c") {
            self.answered = true;
            self.press(COLOR_REPLY);
        }
    }

    pub fn press(&mut self, keys: &str) {
        self.writer.write_all(keys.as_bytes()).expect("typing");
        self.writer.flush().expect("typing");
    }

    pub fn text(&self) -> String {
        self.screen.screen().contents()
    }

    /// The rows as cells, so that a wide character counts as two columns.
    pub fn last_filled_column(&self, containing: &str) -> u16 {
        let screen = self.screen.screen();
        let row = (0..ROWS)
            .find(|row| {
                screen
                    .contents_between(*row, 0, *row, COLUMNS)
                    .contains(containing)
            })
            .unwrap_or_else(|| panic!("no row with {containing}:\n{}", self.text()));
        (0..COLUMNS)
            .rev()
            .find(|column| {
                screen
                    .cell(row, *column)
                    .is_some_and(|cell| !cell.contents().trim().is_empty())
            })
            .expect("a filled cell")
    }

    /// The cell in which `text` begins, in a row without wide characters.
    pub fn cell(&self, text: &str) -> vt100::Cell {
        let screen = self.screen.screen();
        let place = (0..ROWS).find_map(|row| {
            let line = screen.contents_between(row, 0, row, COLUMNS);
            let (before, _) = line.split_once(text)?;
            Some((row, before.chars().count() as u16))
        });
        let (row, column) = place.unwrap_or_else(|| panic!("no {text}:\n{}", self.text()));
        screen.cell(row, column).expect("a cell").clone()
    }

    /// Waits until `text`, which is on the screen already, has this color.
    pub fn wait_for_color(&mut self, text: &str, color: vt100::Color) {
        let deadline = Instant::now() + PATIENCE;
        while self.cell(text).fgcolor() != color {
            let found = self.cell(text).fgcolor();
            assert!(
                Instant::now() < deadline,
                "{text} is {found:?}, not {color:?}"
            );
            self.settle(Duration::from_millis(20));
        }
    }

    /// The row marked as selected.
    pub fn selected(&self) -> String {
        self.text()
            .lines()
            .find(|line| line.contains('▎'))
            .unwrap_or_else(|| panic!("nothing is selected:\n{}", self.text()))
            .trim()
            .to_owned()
    }

    /// Closes the terminal under hiroen, as closing its pane does.
    pub fn hang_up(&mut self) {
        // The reading thread holds the terminal too, and notices only when there is output.
        self.closing.store(true, Ordering::Relaxed);
        self.press(key::DOWN);
        while self.output.recv_timeout(PATIENCE).is_ok() {}
        self.master = None;
        self.writer = Box::new(std::io::sink());
    }

    pub fn wait_for_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(status) = self.child.try_wait().expect("the state of hiroen") {
                return status;
            }
            assert!(Instant::now() < deadline, "hiroen is still running");
            self.settle(Duration::from_millis(5));
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // A failed test must not leave its program behind.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
