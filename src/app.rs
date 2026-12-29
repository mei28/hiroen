//! The pages on the stack and what each action does to them. No I/O.

use std::{
    collections::HashMap,
    iter, mem,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use ratatui::layout::Rect;

use crate::{
    git::GitError,
    keys::{Hints, Keys},
    model::{Answer, DiffRange, Patch, PatchLine, Query, RepoPath, SyntaxSpans, Timestamp},
    rows::{self, Item, Kind, Open, Row, RowId, Span},
    text,
    theme::Role,
};

/// The two clocks: one for waiting, one for ages.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub instant: Instant,
    pub unix: Timestamp,
}

/// Everything the user can do. `keys` decides which key does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    NextGroup,
    PreviousGroup,
    Open,
    Back,
    /// Back, or quit on the first page.
    Leave,
    Quit,
    Copy,
    Refresh,
    /// Opens the list of keys over the page, or closes it.
    Help,
    /// A click on a row of the screen.
    Click {
        y: u16,
    },
}

/// Names one load, so that a late answer finds its page or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoadId(u64);

/// What the outside has to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Load {
        load: LoadId,
        query: Query,
        /// The patch the page already shows. The same patch needs no new highlighting.
        shown: Option<Arc<Patch>>,
    },
    Copy(String),
    Quit,
}

/// What to draw.
#[derive(Debug)]
pub struct View<'a> {
    pub repository: &'a str,
    /// Opened from another page.
    pub nested: bool,
    pub header: &'a [Span],
    pub rows: &'a [Row],
    pub selected: Option<usize>,
    /// The first row on the screen.
    pub top: usize,
    pub footer: Footer<'a>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Footer<'a> {
    /// The keys of the page.
    Hints(&'a str),
    Message(&'a Span),
}

const TOAST_LASTS: Duration = Duration::from_millis(1800);

/// How long a page may load before it replaces the one it was opened from. An answer within
/// this time shows without an empty page in between.
const LOADING_SHOWS_AFTER: Duration = Duration::from_millis(60);

pub struct App {
    repository: String,
    home: Option<PathBuf>,
    hints: Hints,
    /// What the list of keys shows.
    keys: rows::Page,
    body: Rect,
    overview: Page,
    /// The pages opened from the overview, the top one last.
    nested: Vec<Page>,
    /// The list of keys while it is open. It lies over the pages, which load and refresh below it.
    help: Option<List>,
    last_load: u64,
    refresh: Option<Refresh>,
    /// Asked for while a refresh was running, whose answers may be older than the request.
    refresh_again: bool,
    /// Why the last refresh failed. The pages still show what they had.
    error: Option<Span>,
    toast: Option<Toast>,
}

struct Refresh {
    waiting: Vec<LoadId>,
    /// The user asked for it and wants to know when it is done.
    announce: bool,
    error: Option<Span>,
}

struct Toast {
    text: Span,
    until: Instant,
}

impl App {
    /// `body` is the part of the screen that holds the rows. The keys on it are the standard ones.
    pub fn new(repository: &str, home: Option<PathBuf>, body: Rect, now: Now) -> Self {
        let keys = Keys::default();
        Self {
            repository: repository.to_owned(),
            home,
            hints: keys.hints(),
            keys: rows::keys(&keys.groups()),
            body,
            overview: Page::new(Query::Overview, vec![], now),
            nested: vec![],
            help: None,
            last_load: 0,
            refresh: None,
            refresh_again: false,
            error: None,
            toast: None,
        }
    }

    /// Shows these keys in the footer and in the list of keys.
    pub fn with_keys(self, keys: &Keys) -> Self {
        Self {
            hints: keys.hints(),
            keys: rows::keys(&keys.groups()),
            ..self
        }
    }

    pub fn resize(&mut self, body: Rect) {
        if self.body == body {
            return;
        }
        self.body = body;
        let height = self.height();
        for page in self.pages_mut() {
            page.list.settle(height);
        }
        if let Some(list) = &mut self.help {
            list.settle(height);
        }
    }

    pub fn apply(&mut self, action: Action, now: Now) -> Vec<Effect> {
        let (list, height) = self.list_mut();
        let screenful = height.saturating_sub(2).max(1);
        match action {
            Action::Up => list.up(1, height),
            Action::Down => list.down(1, height),
            Action::PageUp => list.up(screenful, height),
            Action::PageDown => list.down(screenful, height),
            Action::First => list.first(height),
            Action::Last => list.last(height),
            Action::NextGroup => list.next_group(height),
            Action::PreviousGroup => list.previous_group(height),
            Action::Click { y } => return self.click(y, now),
            Action::Open => return self.open(now),
            Action::Copy => return self.copy(now),
            Action::Help | Action::Back | Action::Leave if self.help.is_some() => self.help = None,
            Action::Back => {
                self.nested.pop();
            }
            Action::Leave => {
                if self.nested.pop().is_none() {
                    return vec![Effect::Quit];
                }
            }
            Action::Quit => return vec![Effect::Quit],
            Action::Refresh if self.refresh.is_some() => self.refresh_again = true,
            Action::Refresh => return self.start_refresh(true),
            Action::Help => {
                self.toast = None;
                self.help = Some(List::new(self.keys.rows.clone()));
            }
        }
        vec![]
    }

    /// Asks again for the overview, and for the top page if its answer can change. Does
    /// nothing while a refresh is running.
    pub fn refresh(&mut self) -> Vec<Effect> {
        if self.refresh.is_some() {
            return vec![];
        }
        self.start_refresh(false)
    }

    pub fn is_refreshing(&self) -> bool {
        self.refresh.is_some()
    }

    /// Takes what git answered. The answer to a page that is gone is dropped.
    pub fn receive(
        &mut self,
        load: LoadId,
        answer: Result<Answer, GitError>,
        now: Now,
    ) -> Vec<Effect> {
        if let Ok(Answer::Overview(overview)) = &answer {
            let histories = self.nested.iter_mut();
            for page in histories.filter(|page| page.query == Query::History) {
                page.header = rows::history_header(&overview.head);
            }
        }
        let failed = answer.is_err();
        let error = self.show(load, answer, now);

        let Some(refresh) = &mut self.refresh else {
            return vec![];
        };
        refresh.waiting.retain(|waiting| *waiting != load);
        refresh.announce &= !failed;
        refresh.error = refresh.error.take().or(error);
        if !refresh.waiting.is_empty() {
            return vec![];
        }
        self.error = refresh.error.take();
        if refresh.announce {
            self.say("Refreshed", now);
        }
        self.refresh = None;
        if mem::take(&mut self.refresh_again) {
            return self.start_refresh(true);
        }
        vec![]
    }

    /// Returns the error that the page itself does not show.
    fn show(&mut self, load: LoadId, answer: Result<Answer, GitError>, now: Now) -> Option<Span> {
        let height = self.height();
        let home = self.home.clone();
        let page = self.pages_mut().find(|page| page.load == Some(load))?;
        page.load = None;
        let rows = match answer {
            Ok(answer) => page.take(load, answer, home.as_deref(), now.unix)?,
            Err(error) => return page.fail(&error),
        };
        page.list.replace(rows, height);
        None
    }

    /// Colors the patch that `load` brought, from its line `first` on.
    pub fn highlight(&mut self, load: LoadId, first: usize, spans: Vec<SyntaxSpans>) {
        for page in self.pages_mut() {
            if let State::Diff(diff) = &mut page.state
                && diff.load == load
            {
                diff.highlight(&mut page.list.rows, first, spans);
                return;
            }
        }
    }

    /// Whether anything `load` still sends would be shown.
    pub fn wants(&self, load: LoadId) -> bool {
        self.pages().any(|page| {
            page.load == Some(load) || matches!(&page.state, State::Diff(diff) if diff.load == load)
        })
    }

    /// When the screen changes next without an event.
    pub fn deadline(&self, now: Now) -> Option<Instant> {
        let toast = self.toast.as_ref().map(|toast| toast.until);
        let loading = match self.top().state {
            State::Loading { shows_at } => Some(shows_at),
            _ => None,
        };
        let times = toast.into_iter().chain(loading);
        times.filter(|time| *time > now.instant).min()
    }

    pub fn view(&self, now: Now) -> View<'_> {
        let (page, nested) = match self.nested.as_slice() {
            [] => (&self.overview, false),
            [top] if top.is_early(now) => (&self.overview, false),
            [.., below, top] if top.is_early(now) => (below, true),
            [.., top] => (top, true),
        };
        let toast = self.toast.as_ref();
        let toast = toast.filter(|toast| now.instant < toast.until);
        let message = toast.map(|toast| &toast.text).or(self.error.as_ref());
        let footer = |hints| message.map_or(Footer::Hints(hints), Footer::Message);
        if let Some(list) = &self.help {
            return View {
                repository: &self.repository,
                nested: true,
                header: &self.keys.header,
                rows: &list.rows,
                selected: None,
                top: list.top,
                footer: footer(&self.hints.list),
            };
        }
        let hints = if nested {
            &self.hints.nested
        } else {
            &self.hints.first_page
        };
        View {
            repository: &self.repository,
            nested,
            header: &page.header,
            rows: if page.is_early(now) {
                &[]
            } else {
                &page.list.rows
            },
            selected: page.list.index(),
            top: page.list.top,
            footer: footer(hints),
        }
    }

    fn height(&self) -> usize {
        usize::from(self.body.height)
    }

    fn pages(&self) -> impl Iterator<Item = &Page> {
        iter::once(&self.overview).chain(&self.nested)
    }

    fn pages_mut(&mut self) -> impl Iterator<Item = &mut Page> {
        iter::once(&mut self.overview).chain(&mut self.nested)
    }

    fn top(&self) -> &Page {
        self.nested.last().unwrap_or(&self.overview)
    }

    /// The rows that the keys and the mouse act on.
    fn list(&self) -> &List {
        self.help.as_ref().unwrap_or(&self.top().list)
    }

    /// The same, with the number of rows that are on the screen.
    fn list_mut(&mut self) -> (&mut List, usize) {
        let height = self.height();
        let top = self.nested.last_mut().unwrap_or(&mut self.overview);
        (self.help.as_mut().unwrap_or(&mut top.list), height)
    }

    fn say(&mut self, text: impl AsRef<str>, now: Now) {
        self.toast = Some(Toast {
            text: Span::new(Role::Dim, text),
            until: now.instant + TOAST_LASTS,
        });
    }

    fn click(&mut self, y: u16, now: Now) -> Vec<Effect> {
        if !self.body.rows().any(|line| line.y == y) {
            return vec![];
        }
        let row = usize::from(y - self.body.y);
        let (list, height) = self.list_mut();
        let index = list.top + row;
        let clicked = list.rows.get(index).and_then(Row::id).cloned();
        if clicked.is_none() {
            return vec![];
        }
        if clicked == list.selected {
            return self.open(now);
        }
        list.selected = clicked;
        list.settle(height);
        vec![]
    }

    fn open(&mut self, now: Now) -> Vec<Effect> {
        match self.list().item().and_then(|item| item.open.clone()) {
            None => vec![],
            Some(Open::Say(text)) => {
                self.say(text, now);
                vec![]
            }
            Some(Open::Page { query, header }) => {
                // It can be about a row of the page that is left, such as why it does not open.
                self.toast = None;
                let load = self.next_load();
                let mut page = Page::new(query, header, now);
                let effect = page.ask(load);
                self.nested.push(page);
                vec![effect]
            }
        }
    }

    fn copy(&mut self, now: Now) -> Vec<Effect> {
        let Some(text) = self.list().item().and_then(|item| item.copy.clone()) else {
            return vec![];
        };
        self.say(format!("Copied {text}"), now);
        vec![Effect::Copy(text)]
    }

    fn next_load(&mut self) -> LoadId {
        self.last_load += 1;
        LoadId(self.last_load)
    }

    fn start_refresh(&mut self, announce: bool) -> Vec<Effect> {
        let mut waiting = vec![self.next_load()];
        let mut effects = vec![self.overview.ask(waiting[0])];
        let load = self.next_load();
        if let Some(top) = self.nested.last_mut()
            && top.load.is_none()
            && top.can_change()
        {
            waiting.push(load);
            effects.push(top.ask(load));
        }
        self.refresh = Some(Refresh {
            waiting,
            announce,
            error: None,
        });
        effects
    }
}

/// One page: a question to git and the rows that answer it.
struct Page {
    query: Query,
    header: Vec<Span>,
    list: List,
    state: State,
    /// The answer it waits for.
    load: Option<LoadId>,
}

enum State {
    /// No answer yet. The page itself shows from `shows_at` on.
    Loading {
        shows_at: Instant,
    },
    /// The first load failed, and the rows say why.
    Failed,
    Ready,
    Diff(Diff),
}

impl Page {
    fn new(query: Query, header: Vec<Span>, now: Now) -> Self {
        Self {
            query,
            header,
            list: List::new(rows::loading()),
            state: State::Loading {
                shows_at: now.instant + LOADING_SHOWS_AFTER,
            },
            load: None,
        }
    }

    fn ask(&mut self, load: LoadId) -> Effect {
        self.load = Some(load);
        Effect::Load {
            load,
            query: self.query.clone(),
            shown: match &self.state {
                State::Diff(diff) => Some(Arc::clone(&diff.patch)),
                _ => None,
            },
        }
    }

    /// Too early to say that it is loading.
    fn is_early(&self, now: Now) -> bool {
        matches!(self.state, State::Loading { shows_at } if now.instant < shows_at)
    }

    /// Whether git may answer differently the next time.
    fn can_change(&self) -> bool {
        if let State::Failed = self.state {
            return true;
        }
        match &self.query {
            Query::Overview
            | Query::Contents
            | Query::History
            | Query::File { .. }
            | Query::Branch(_)
            | Query::Worktree(_) => true,
            Query::Commit(_) => false,
            Query::Diff(target) => match target.range {
                DiffRange::Uncommitted { .. } | DiffRange::Untracked { .. } => true,
                DiffRange::Commit(_) | DiffRange::Between { .. } => false,
            },
        }
    }

    /// Turns an answer into rows. None means that the rows stay as they are.
    fn take(
        &mut self,
        load: LoadId,
        answer: Answer,
        home: Option<&Path>,
        now: Timestamp,
    ) -> Option<Vec<Row>> {
        let page = match (&self.query, answer) {
            (Query::Diff(target), Answer::Diff(patch)) => {
                let path = target.path.clone();
                return self.take_patch(load, &path, patch);
            }
            (Query::Overview, Answer::Overview(overview)) => rows::overview(&overview, home, now),
            (Query::Commit(_), Answer::Commit(detail)) => rows::commit(&detail, now),
            (Query::Branch(_), Answer::Branch(detail)) => rows::branch(&detail, now),
            (Query::Worktree(_), Answer::Worktree(detail)) => rows::worktree(&detail, home, now),
            (Query::History, Answer::History(commits)) => rows::Page {
                header: mem::take(&mut self.header),
                rows: rows::history(&commits, now),
            },
            (query, answer) => unreachable!("{query:?} was answered with {answer:?}"),
        };
        self.state = State::Ready;
        self.header = page.header;
        Some(page.rows)
    }

    /// Returns None when the page already shows this patch. It then stays with its first load,
    /// whose colors may still be on their way.
    fn take_patch(&mut self, load: LoadId, path: &RepoPath, patch: Patch) -> Option<Vec<Row>> {
        let shown = match &self.state {
            State::Diff(diff) => Some(diff),
            _ => None,
        };
        if shown.is_some_and(|diff| *diff.patch == patch) {
            return None;
        }
        if let Some(header) = rows::diff_header(path, &patch) {
            self.header = header;
        }
        let diff = Diff::new(load, patch, shown);
        let rows = rows::diff(path, &diff.patch, &diff.syntax);
        self.state = State::Diff(diff);
        Some(rows)
    }

    /// Shows the error as rows, or returns it when there are rows of an earlier answer to keep.
    fn fail(&mut self, error: &GitError) -> Option<Span> {
        match self.state {
            State::Loading { .. } | State::Failed => {
                self.state = State::Failed;
                self.list = List::new(rows::failure(error));
                None
            }
            State::Ready | State::Diff(_) => {
                Some(Span::new(Role::Error, text::one_line(&error.to_string())))
            }
        }
    }
}

/// A patch and its colors, which arrive later and in parts.
struct Diff {
    load: LoadId,
    patch: Arc<Patch>,
    /// One for each line of the patch, counted over all hunks.
    syntax: Vec<SyntaxSpans>,
}

impl Diff {
    /// A line that `before` already showed keeps its colors until its own arrive, so that a
    /// file being edited does not lose them on every refresh.
    fn new(load: LoadId, patch: Patch, before: Option<&Diff>) -> Self {
        let known: HashMap<&str, &SyntaxSpans> = before
            .into_iter()
            .flat_map(|before| rows::patch_lines(&before.patch).zip(&before.syntax))
            .map(|(line, syntax)| (line.text.as_str(), syntax))
            .collect();
        let colors = |line: &PatchLine| known.get(line.text.as_str()).copied().cloned();
        let syntax = rows::patch_lines(&patch).map(|line| colors(line).unwrap_or_default());
        let syntax = syntax.collect();
        Self {
            load,
            patch: Arc::new(patch),
            syntax,
        }
    }

    fn highlight(&mut self, rows: &mut [Row], first: usize, spans: Vec<SyntaxSpans>) {
        let digits = rows::number_width(&self.patch);
        // The lines of the patch are the only rows of a diff that can be selected.
        let rows = rows.iter_mut().filter(|row| is_item(row));
        let lines = rows
            .zip(rows::patch_lines(&self.patch))
            .zip(&mut self.syntax);
        for (((row, line), syntax), spans) in lines.skip(first).zip(spans) {
            row.left = rows::line_spans(line, digits, &spans);
            *syntax = spans;
        }
    }
}

/// Rows with a selection and a scroll offset. `move`, `jump` and `draw` of the mock.
struct List {
    rows: Vec<Row>,
    /// What is selected, not where, so that it survives a refresh.
    selected: Option<RowId>,
    /// The first row on the screen.
    top: usize,
}

impl List {
    fn new(rows: Vec<Row>) -> Self {
        let selected = rows.iter().find_map(Row::id).cloned();
        Self {
            rows,
            selected,
            top: 0,
        }
    }

    fn index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|row| row.id() == Some(selected))
    }

    fn item(&self) -> Option<&Item> {
        self.rows.get(self.index()?)?.item()
    }

    fn select(&mut self, index: usize, height: usize) {
        self.selected = self.rows[index].id().cloned();
        self.settle(height);
    }

    fn down(&mut self, count: usize, height: usize) {
        let Some(mut index) = self.index() else {
            return self.scroll_to(self.top + count, height);
        };
        // The selection can be below the screen after `up` has scrolled past the first item.
        let unseen = (index + 1 + margin(height)).saturating_sub(self.top + height);
        let scrolled = unseen.min(count);
        self.scroll_to(self.top + scrolled, height);
        for _ in scrolled..count {
            match self.item_after(index) {
                Some(next) => index = next,
                None => break,
            }
        }
        if scrolled == count {
            return;
        }
        if self.item_after(index).is_none() {
            self.top = self.rows.len();
        }
        self.select(index, height);
    }

    fn up(&mut self, count: usize, height: usize) {
        let Some(mut index) = self.index() else {
            return self.scroll_to(self.top.saturating_sub(count), height);
        };
        let mut left = count;
        while left > 0
            && let Some(before) = self.item_before(index)
        {
            index = before;
            left -= 1;
        }
        if left < count {
            self.select(index, height);
        }
        // Rows above the first item, such as a long commit message, are read by scrolling.
        self.scroll_to(self.top.saturating_sub(left), height);
    }

    fn first(&mut self, height: usize) {
        self.top = 0;
        if let Some(index) = self.rows.iter().position(is_item) {
            self.select(index, height);
        }
    }

    fn last(&mut self, height: usize) {
        self.scroll_to(self.rows.len(), height);
        if let Some(index) = self.rows.iter().rposition(is_item) {
            self.select(index, height);
        }
    }

    fn next_group(&mut self, height: usize) {
        let Some(index) = self.index() else { return };
        let next = self.group_starts().find(|start| *start > index);
        if let Some(start) = next {
            self.select(start, height);
        }
    }

    fn previous_group(&mut self, height: usize) {
        let Some(index) = self.index() else { return };
        let previous = self.group_starts().filter(|start| *start < index).last();
        if let Some(start) = previous {
            self.select(start, height);
        }
    }

    /// The first item after each heading.
    fn group_starts(&self) -> impl Iterator<Item = usize> {
        let headings = self.rows.iter().enumerate();
        let headings = headings.filter(|(_, row)| matches!(row.kind, Kind::Heading | Kind::Hunk));
        headings.filter_map(|(index, _)| self.item_after(index))
    }

    fn item_after(&self, index: usize) -> Option<usize> {
        let mut after = self.rows.iter().skip(index + 1);
        after.position(is_item).map(|offset| index + 1 + offset)
    }

    fn item_before(&self, index: usize) -> Option<usize> {
        self.rows[..index].iter().rposition(is_item)
    }

    /// Takes newer rows for the same page. The selected thing stays selected and stays where it
    /// is on the screen. When it is gone, the nearest item to its old place is selected.
    fn replace(&mut self, rows: Vec<Row>, height: usize) {
        let before = self.index();
        self.rows = rows;
        let items = self.rows.iter().enumerate().filter(|(_, row)| is_item(row));
        let mut items = items.map(|(index, _)| index);
        let after = match before {
            Some(before) => self
                .index()
                .or_else(|| items.min_by_key(|index| index.abs_diff(before))),
            None => items.next(),
        };
        // At the very top the first rows stay in sight, so that a new one is seen.
        if self.top > 0
            && let (Some(before), Some(after)) = (before, after)
        {
            self.top = (self.top + after).saturating_sub(before);
        }
        self.selected = after.and_then(|index| self.rows[index].id()).cloned();
        self.settle(height);
    }

    fn scroll_to(&mut self, top: usize, height: usize) {
        self.top = top.min(self.rows.len().saturating_sub(height));
    }

    /// Scrolls until the selection is on the screen, with one more row beyond it.
    fn settle(&mut self, height: usize) {
        if let Some(index) = self.index() {
            let margin = margin(height);
            if index < self.top + margin {
                self.top = index.saturating_sub(margin);
            }
            if index + 1 + margin > self.top + height {
                self.top = index + 1 + margin - height;
            }
            if self.item_before(index).is_none() && index + 1 < height {
                self.top = 0;
            }
        }
        self.scroll_to(self.top, height);
    }
}

fn is_item(row: &Row) -> bool {
    row.item().is_some()
}

/// The rows to keep in sight beyond the selection. A screen of one or two rows has no room.
fn margin(height: usize) -> usize {
    usize::from(height >= 3)
}
