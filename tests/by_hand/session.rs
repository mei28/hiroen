//! A session that shows a repository through App alone.

use std::time::{Duration, Instant};

use hiroen::{
    app::{Action, App, Effect, LoadId, Now},
    model::Query,
    theme::{Palette, Theme},
    ui,
};
use ratatui::{Terminal, backend::TestBackend, layout::Rect, style::Style};

use crate::by_hand::{NOW, World};

/// App with a screen. Loads are answered at once, unless `hold` is set.
pub struct Session {
    pub app: App,
    pub world: World,
    pub terminal: Terminal<TestBackend>,
    pub start: Instant,
    pub elapsed: Duration,
    pub hold: bool,
    pub held: Vec<(LoadId, Query)>,
}

impl Session {
    pub fn open(world: World, width: u16, height: u16) -> Self {
        let mut session = Self::closed(world, width, height);
        session.refresh();
        session
    }

    /// Before the overview is asked for.
    pub fn closed(world: World, width: u16, height: u16) -> Self {
        let area = Rect::new(0, 0, width, height);
        let start = Instant::now();
        let now = Now {
            instant: start,
            unix: NOW,
        };
        Self {
            app: App::new(
                world.repository,
                Some("/home/mei".into()),
                ui::body(area),
                now,
            ),
            world,
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            start,
            elapsed: Duration::ZERO,
            hold: false,
            held: vec![],
        }
    }

    pub fn now(&self) -> Now {
        Now {
            instant: self.start + self.elapsed,
            unix: NOW,
        }
    }

    /// Returns what is left to do outside: everything except answering loads.
    pub fn press(&mut self, action: Action) -> Vec<Effect> {
        let effects = self.app.apply(action, self.now());
        self.perform(effects)
    }

    pub fn press_all(&mut self, actions: impl IntoIterator<Item = Action>) {
        for action in actions {
            self.press(action);
        }
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.terminal.backend_mut().resize(width, height);
        self.app.resize(ui::body(Rect::new(0, 0, width, height)));
    }

    pub fn refresh(&mut self) {
        let effects = self.app.refresh();
        self.perform(effects);
    }

    fn perform(&mut self, mut effects: Vec<Effect>) -> Vec<Effect> {
        let mut rest = vec![];
        while let Some(effect) = effects.pop() {
            match effect {
                Effect::Load { load, query, .. } if self.hold => self.held.push((load, query)),
                Effect::Load { load, query, .. } => {
                    let answer = self.world.answer(&query);
                    effects.extend(self.app.receive(load, answer, self.now()));
                }
                other => rest.push(other),
            }
        }
        rest
    }

    /// Answers the loads that were held back, in the order they were asked.
    pub fn answer_held(&mut self) {
        for (load, query) in std::mem::take(&mut self.held) {
            let answer = self.world.answer(&query);
            let effects = self.app.receive(load, answer, self.now());
            self.perform(effects);
        }
    }

    /// Answers only those of the held loads, and leaves the others.
    pub fn answer_only(&mut self, is_it: impl Fn(&Query) -> bool) {
        let held = std::mem::take(&mut self.held);
        let (now, later) = held.into_iter().partition(|(_, query)| is_it(query));
        self.held = now;
        self.answer_held();
        self.held.splice(0..0, later);
    }

    pub fn theme() -> Theme {
        let mut palette = Palette {
            foreground: Some((0xf2, 0xe6, 0xc8)),
            background: Some((0x1a, 0x1a, 0x1a)),
            ..Palette::default()
        };
        palette.ansi[1] = Some((0xe8, 0x53, 0x4f));
        palette.ansi[2] = Some((0x8d, 0xba, 0x74));
        palette.ansi[3] = Some((0xd9, 0xa9, 0x3c));
        Theme::new(&palette, true)
    }

    pub fn draw(&mut self) {
        let now = self.now();
        let app = &self.app;
        self.terminal
            .draw(|frame| ui::draw(frame.buffer_mut(), &app.view(now), &Self::theme()))
            .unwrap();
    }

    /// The screen as text, each line without its trailing blanks.
    pub fn lines(&mut self) -> Vec<String> {
        self.draw();
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                let mut line = String::new();
                let mut x = 0;
                while x < buffer.area.width {
                    let symbol = buffer[(x, y)].symbol();
                    line.push_str(symbol);
                    x += u16::try_from(hiroen::text::width(symbol).max(1)).unwrap();
                }
                line.trim_end().to_owned()
            })
            .collect()
    }

    /// The text of the selected row, without the bar.
    pub fn selected(&mut self) -> String {
        let lines = self.lines();
        let mut marked = lines.iter().filter(|line| line.starts_with('▎'));
        let selected = marked.next().expect("a row is selected");
        assert!(marked.next().is_none(), "one row is selected: {lines:#?}");
        selected.trim_start_matches('▎').trim().to_owned()
    }

    pub fn style_at(&mut self, needle: &str) -> Style {
        let lines = self.lines();
        let (y, line) = lines
            .iter()
            .enumerate()
            .find(|(_, line)| line.contains(needle))
            .unwrap_or_else(|| panic!("no {needle:?} in {lines:#?}"));
        let x = hiroen::text::width(line.split(needle).next().unwrap());
        self.terminal.backend().buffer()[(u16::try_from(x).unwrap(), u16::try_from(y).unwrap())]
            .style()
    }
}
