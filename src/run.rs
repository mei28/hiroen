//! The event loop: keys, answers and the refresh timer.

use std::{
    collections::HashMap,
    io, mem,
    ops::ControlFlow,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use nix::sys::{
    resource::{UsageWho, getrusage},
    time::TimeValLike,
};
use ratatui::crossterm::event::KeyEvent;
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM, SIGWINCH},
    iterator::Signals,
};

use crate::{
    app::{Action, App, Effect, LoadId, Now},
    config::Config,
    git::GitError,
    highlight,
    keys::{self, Edit, Keys},
    model::{Answer, Patch, Query, SyntaxSpans, Timestamp},
    terminal::{
        Reader, Screen,
        input::{Input, Parser, Slot},
    },
    theme::{Colors, Palette, Theme},
    ui,
};

/// How long the first frame waits for the terminal to report its colors.
const COLORS_TAKE_AT_MOST: Duration = Duration::from_millis(200);

/// The wait after a refresh is at least this many times its CPU time, which is 1% of a core.
const REST_PER_CPU_TIME: u32 = 100;

/// How long an escape may be the start of a sequence before it is the Escape key.
const ESCAPE_WAITS: Duration = Duration::from_millis(25);
/// The same for an escape that came right behind other input. Held arrow keys on a busy machine
/// are cut anywhere, and taking the cut for the Escape key would close hiroen.
const CUT_ESCAPE_WAITS: Duration = Duration::from_millis(250);

/// What hiroen learns about its surroundings before it starts.
pub struct Setup {
    /// The name in the header.
    pub repository: String,
    /// Shown as "~" in paths.
    pub home: Option<PathBuf>,
    pub shows_rgb: bool,
}

enum Message {
    Input(Vec<u8>),
    TerminalGone(io::Error),
    Resized,
    Terminated,
    Answered(LoadId, Result<Answer, GitError>),
    /// The colors of some lines of a patch, from the given line on.
    Highlighted(LoadId, usize, Vec<SyntaxSpans>),
    /// The thread of a load has nothing more to say.
    LoadEnded(LoadId),
}

/// Shows the repository until the user quits. `answer` asks git and may block.
pub fn run<A>(screen: Screen, setup: Setup, answer: A) -> io::Result<()>
where
    A: Fn(&Query) -> Result<Answer, GitError> + Send + Sync + 'static,
{
    run_with(Config::default(), screen, setup, answer)
}

/// The same with the settings of the person.
pub fn run_with<A>(config: Config, screen: Screen, setup: Setup, answer: A) -> io::Result<()>
where
    A: Fn(&Query) -> Result<Answer, GitError> + Send + Sync + 'static,
{
    let (sender, messages) = mpsc::channel();
    watch_input(screen.reader()?, sender.clone())?;
    watch_signals(sender.clone())?;
    let mut session = Session::start(config, screen, setup, answer, sender)?;
    loop {
        let first = wait(&messages, session.wakes_at());
        for message in first.into_iter().chain(messages.try_iter()) {
            if session.handle(message)?.is_break() {
                return session.screen.leave();
            }
        }
        if session.escape_when_due()?.is_break() {
            return session.screen.leave();
        }
        session.find_typed();
        session.refresh_when_due()?;
        session.stop_unwanted_loads();
        session.draw()?;
    }
}

/// The next message, or None when `until` has come first.
fn wait(messages: &Receiver<Message>, until: Option<Instant>) -> Option<Message> {
    let result = match until {
        None => messages.recv().map_err(RecvTimeoutError::from),
        Some(until) => messages.recv_timeout(until.saturating_duration_since(Instant::now())),
    };
    match result {
        Ok(message) => Some(message),
        Err(RecvTimeoutError::Timeout) => None,
        Err(RecvTimeoutError::Disconnected) => unreachable!("the session keeps a sender"),
    }
}

fn watch_input(mut reader: Reader, sender: Sender<Message>) -> io::Result<()> {
    spawn("input", move || {
        loop {
            let (message, is_last) = match reader.read() {
                Ok(bytes) => (Message::Input(bytes), false),
                Err(error) => (Message::TerminalGone(error), true),
            };
            if sender.send(message).is_err() || is_last {
                return;
            }
        }
    })
}

fn watch_signals(sender: Sender<Message>) -> io::Result<()> {
    let mut signals = Signals::new([SIGWINCH, SIGTERM, SIGINT, SIGHUP])?;
    spawn("signals", move || {
        for signal in signals.forever() {
            let message = match signal {
                SIGWINCH => Message::Resized,
                _ => Message::Terminated,
            };
            if sender.send(message).is_err() {
                return;
            }
        }
    })
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new().name(name.to_owned()).spawn(work)?;
    Ok(())
}

struct Session<A> {
    screen: Screen,
    app: App,
    keys: Keys,
    parser: Parser,
    escape_until: Option<Instant>,
    /// The end of the text of a search, which the page has not looked for yet.
    typed: String,
    /// What is typed comes from the clipboard.
    is_pasting: bool,
    shows_rgb: bool,
    /// Those of the configuration.
    colors: Option<Colors>,
    palette: Palette,
    theme: Theme,
    /// Until then the first frame waits for the terminal's colors.
    colors_until: Option<Instant>,
    refreshes: Refreshes,
    refresh_every: Duration,
    answer: Arc<A>,
    /// The running loads, each with the flag that tells its thread to stop.
    loads: HashMap<LoadId, Arc<AtomicBool>>,
    sender: Sender<Message>,
}

enum Refreshes {
    /// With the CPU time hiroen and its children had used at the start.
    Running {
        cpu: Duration,
    },
    Next(Instant),
}

impl<A> Session<A>
where
    A: Fn(&Query) -> Result<Answer, GitError> + Send + Sync + 'static,
{
    /// Asks the terminal for its colors and git for the overview, at the same time.
    fn start(
        config: Config,
        mut screen: Screen,
        setup: Setup,
        answer: A,
        sender: Sender<Message>,
    ) -> io::Result<Self> {
        let now = now();
        let mut colors_until = None;
        let colors = config.colors;
        let depend_on_it = colors.as_ref().is_some_and(Colors::need_the_background);
        if setup.shows_rgb || depend_on_it {
            screen.ask_for_colors()?;
            colors_until = Some(now.instant + COLORS_TAKE_AT_MOST);
        }
        let palette = Palette::default();
        let app = App::new(&setup.repository, setup.home, ui::body(screen.area()), now);
        let mut session = Self {
            app: app
                .with_keys(&config.keys)
                .with_recent_commits(config.recent_commits),
            keys: config.keys,
            screen,
            parser: Parser::default(),
            escape_until: None,
            typed: String::new(),
            is_pasting: false,
            shows_rgb: setup.shows_rgb,
            theme: theme(&palette, setup.shows_rgb, colors.as_ref()),
            colors,
            palette,
            colors_until,
            refreshes: Refreshes::Next(now.instant),
            refresh_every: config.refresh_every,
            answer: Arc::new(answer),
            loads: HashMap::new(),
            sender,
        };
        session.refresh_when_due()?;
        Ok(session)
    }

    /// When there is something to do without a message.
    fn wakes_at(&self) -> Option<Instant> {
        let refresh = match self.refreshes {
            Refreshes::Running { .. } => None,
            Refreshes::Next(time) => Some(time),
        };
        let times = [
            refresh,
            self.escape_until,
            self.colors_until,
            self.app.deadline(now()),
        ];
        times.into_iter().flatten().min()
    }

    fn handle(&mut self, message: Message) -> io::Result<ControlFlow<()>> {
        match message {
            Message::Input(bytes) => {
                let inputs = self.parser.feed(&bytes);
                let wait = if bytes.len() > 1 {
                    CUT_ESCAPE_WAITS
                } else {
                    ESCAPE_WAITS
                };
                let has_escape = self.parser.has_escape();
                self.escape_until = has_escape.then(|| Instant::now() + wait);
                for input in inputs {
                    if self.handle_input(input)?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                }
            }
            Message::TerminalGone(error) => return Err(error),
            Message::Terminated => return Ok(ControlFlow::Break(())),
            Message::Resized => {
                let area = self.screen.fit()?;
                self.app.resize(ui::body(area));
            }
            Message::Answered(load, answer) => {
                let effects = self.app.receive(load, answer, now());
                return self.perform(effects);
            }
            Message::Highlighted(load, first, spans) => self.app.highlight(load, first, spans),
            Message::LoadEnded(load) => {
                self.loads.remove(&load);
                self.time_refresh()?;
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn handle_input(&mut self, input: Input) -> io::Result<ControlFlow<()>> {
        let action = match input {
            Input::Key(key) if self.app.is_typing() => self.edit(&key),
            Input::Key(key) => self.keys.action(&key),
            Input::PasteStarts => {
                self.is_pasting = self.app.is_typing();
                None
            }
            Input::PasteEnds => {
                self.is_pasting = false;
                None
            }
            Input::Mouse(mouse) => keys::mouse_action(&mouse),
            Input::Attributes => {
                self.colors_until = None;
                None
            }
            Input::Color(slot, rgb) => {
                match slot {
                    Slot::Ansi(index) => self.palette.ansi[usize::from(index)] = Some(rgb),
                    Slot::Foreground => self.palette.foreground = Some(rgb),
                    Slot::Background => self.palette.background = Some(rgb),
                }
                self.theme = theme(&self.palette, self.shows_rgb, self.colors.as_ref());
                None
            }
        };
        match action {
            Some(action) => {
                self.find_typed();
                let effects = self.app.apply(action, now());
                // The end of a paste may never come, and the next search is another one.
                self.is_pasting &= self.app.is_typing();
                self.perform(effects)
            }
            None => Ok(ControlFlow::Continue(())),
        }
    }

    /// Changes the text of the search. Returns what a key does that is not for the text.
    fn edit(&mut self, key: &KeyEvent) -> Option<Action> {
        let edit = if self.is_pasting {
            Edit::of_pasted(key)
        } else {
            Edit::of(key)
        };
        match edit {
            Some(Edit::Insert(character)) => {
                self.typed.push(character);
                None
            }
            Some(Edit::Erase) => {
                self.find_typed();
                self.app.erase();
                None
            }
            Some(Edit::Clear) => Some(Action::Leave),
            None => self.keys.action(key),
        }
    }

    /// Hands over the characters that have arrived together, so that the page looks for them once.
    fn find_typed(&mut self) {
        if !self.typed.is_empty() {
            self.app.type_text(&mem::take(&mut self.typed));
        }
    }

    fn perform(&mut self, effects: Vec<Effect>) -> io::Result<ControlFlow<()>> {
        self.time_refresh()?;
        for effect in effects {
            match effect {
                Effect::Load { load, query, shown } => self.load(load, query, shown)?,
                Effect::Copy(text) => self.screen.copy(&text)?,
                Effect::Quit => return Ok(ControlFlow::Break(())),
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    /// Asks git on a thread of its own, which then colors the patch if there is a new one.
    fn load(&mut self, load: LoadId, query: Query, shown: Option<Arc<Patch>>) -> io::Result<()> {
        let stop = Arc::new(AtomicBool::new(false));
        self.loads.insert(load, Arc::clone(&stop));
        let answer = Arc::clone(&self.answer);
        let sender = self.sender.clone();
        // A failing send means that hiroen is about to end.
        let send = move |message| sender.send(message).is_ok();
        spawn("load", move || {
            let answer = answer(&query);
            let patch = match &answer {
                Ok(Answer::Diff(patch)) if shown.as_deref() != Some(patch) => Some(patch.clone()),
                _ => None,
            };
            send(Message::Answered(load, answer));
            if let (Query::Diff(target), Some(patch)) = (&query, patch) {
                highlight::highlight(&target.path, &patch, &mut |first, spans| {
                    !stop.load(Ordering::Relaxed) && send(Message::Highlighted(load, first, spans))
                });
            }
            send(Message::LoadEnded(load));
        })
    }

    fn stop_unwanted_loads(&self) {
        for (load, stop) in &self.loads {
            if !self.app.wants(*load) {
                stop.store(true, Ordering::Relaxed);
            }
        }
    }

    fn escape_when_due(&mut self) -> io::Result<ControlFlow<()>> {
        if self
            .escape_until
            .is_some_and(|until| until <= Instant::now())
        {
            self.escape_until = None;
            if let Some(escape) = self.parser.take_escape() {
                return self.handle_input(escape);
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn refresh_when_due(&mut self) -> io::Result<()> {
        if let Refreshes::Next(time) = self.refreshes
            && time <= Instant::now()
        {
            let effects = self.app.refresh();
            let _: ControlFlow<()> = self.perform(effects)?;
        }
        Ok(())
    }

    /// Notices the start and the end of a refresh and sets the time of the next one. The end
    /// waits for all threads, so that coloring a patch counts as well.
    fn time_refresh(&mut self) -> io::Result<()> {
        match self.refreshes {
            Refreshes::Next(_) if self.app.is_refreshing() => {
                self.refreshes = Refreshes::Running { cpu: cpu_time()? };
            }
            Refreshes::Running { cpu } if !self.app.is_refreshing() && self.loads.is_empty() => {
                let rest = rest_after(self.refresh_every, cpu_time()?.saturating_sub(cpu));
                self.refreshes = Refreshes::Next(Instant::now() + rest);
            }
            Refreshes::Next(_) | Refreshes::Running { .. } => {}
        }
        Ok(())
    }

    fn draw(&mut self) -> io::Result<()> {
        let now = now();
        if self.colors_until.is_some_and(|until| now.instant < until) {
            return Ok(());
        }
        self.colors_until = None;
        self.screen.draw(&self.app.view(now), &self.theme)
    }
}

fn theme(palette: &Palette, shows_rgb: bool, colors: Option<&Colors>) -> Theme {
    match colors {
        Some(colors) => Theme::with_colors(palette, shows_rgb, colors),
        None => Theme::without_colors(),
    }
}

fn now() -> Now {
    let unix = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_secs() as Timestamp,
        Err(before) => -(before.duration().as_secs() as Timestamp),
    };
    Now {
        instant: Instant::now(),
        unix,
    }
}

/// The wait after a refresh that took this CPU time.
fn rest_after(interval: Duration, cpu: Duration) -> Duration {
    interval.max(cpu * REST_PER_CPU_TIME)
}

/// Of this process and of the children it has waited for.
fn cpu_time() -> io::Result<Duration> {
    let mut micros = 0;
    for who in [UsageWho::RUSAGE_SELF, UsageWho::RUSAGE_CHILDREN] {
        let usage = getrusage(who)?;
        micros += (usage.user_time() + usage.system_time()).num_microseconds();
    }
    Ok(Duration::from_micros(micros.unsigned_abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest_after(cpu: Duration) -> Duration {
        super::rest_after(Config::default().refresh_every, cpu)
    }

    #[test]
    fn refreshes_come_every_five_seconds_or_take_one_percent_of_a_core() {
        for (cpu, rest) in [(0, 5_000), (50, 5_000), (51, 5_100), (2_000, 200_000)] {
            assert_eq!(
                rest_after(Duration::from_millis(cpu)),
                Duration::from_millis(rest)
            );
        }
    }

    #[test]
    fn a_short_interval_is_kept_only_by_a_cheap_refresh() {
        for (interval, cpu, rest) in [
            (1, 10, 1_000),
            (1, 11, 1_100),
            (1, 60, 6_000),
            (60, 60, 60_000),
            (60, 2_000, 200_000),
            (3_600, 2_000, 3_600_000),
        ] {
            let interval = Duration::from_secs(interval);
            assert_eq!(
                super::rest_after(interval, Duration::from_millis(cpu)),
                Duration::from_millis(rest),
                "{interval:?} and {cpu} ms"
            );
        }
    }
}
