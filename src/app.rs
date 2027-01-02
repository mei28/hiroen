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
    history::{Arrival, Place, Way},
    keys::{Hints, Keys},
    model::{
        Answer, Contents, DiffLine, DiffRange, FileCommit, Overview, Patch, PatchLine, Query,
        RECENT_COMMITS, RepoPath, SyntaxSpans, Timestamp,
    },
    rows::{self, Item, Kind, Open, Row, RowId, Span},
    search::{self, Words},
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
    /// Opens the history of the file or function in the selected row.
    History,
    Back,
    /// Back, or quit on the first page.
    Leave,
    Quit,
    Copy,
    Refresh,
    /// Lets a person type what to find on the page.
    Search,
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

/// Numbers the loads.
#[derive(Default)]
struct Loads {
    last: u64,
}

impl Loads {
    fn next(&mut self) -> LoadId {
        self.last += 1;
        LoadId(self.last)
    }
}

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
    /// What the header says behind the name of the repository. On a nested page its title comes first.
    pub header: &'a [Span],
    /// The search of the page while it is open. The header then shows it.
    pub search: Option<Typed<'a>>,
    pub rows: &'a [Row],
    pub selected: Option<usize>,
    /// The first row on the screen.
    pub top: usize,
    pub footer: Footer<'a>,
}

/// What a person has typed into a search.
#[derive(Debug)]
pub struct Typed<'a> {
    pub text: &'a str,
    /// How many rows match. None while no word is typed or git has not answered everything yet.
    pub matches: Option<usize>,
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

/// How long git may look for a history before the footer says so. The page stays as it is meanwhile, so this
/// can be longer than for one that loads.
const LOOKING_SHOWS_AFTER: Duration = Duration::from_millis(200);

pub struct App {
    repository: String,
    home: Option<PathBuf>,
    hints: Hints,
    /// What the list of keys shows.
    keys: rows::Page,
    /// How many commits of a file show above its functions.
    recent_commits: usize,
    body: Rect,
    overview: Page,
    /// What a search on the first screen looks through, from its start until it is cleared. It is
    /// never shown itself. It is a page so that it loads, fails and refreshes as the others do.
    everything: Option<Page>,
    /// The pages opened from the overview, the top one last.
    nested: Vec<Page>,
    /// The list of keys while it is open. It lies over the pages, which load and refresh below it.
    help: Option<List>,
    loads: Loads,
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
            recent_commits: RECENT_COMMITS,
            body,
            overview: Page::new(Query::Overview, vec![], now),
            everything: None,
            nested: vec![],
            help: None,
            loads: Loads::default(),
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

    /// Lists at most this many commits of a file above its functions, as the first screen does.
    pub fn with_recent_commits(self, recent_commits: usize) -> Self {
        Self {
            recent_commits,
            ..self
        }
    }

    pub fn resize(&mut self, body: Rect) {
        if self.body == body {
            return;
        }
        self.body = body;
        for page in self.pages_mut() {
            page.settle(body);
        }
        if let Some(list) = &mut self.help {
            list.settle(usize::from(body.height));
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
            Action::History => return self.open_history(now),
            Action::Copy => return self.copy(now),
            Action::Help | Action::Back | Action::Leave if self.help.is_some() => self.help = None,
            Action::Search => return self.start_search(now),
            Action::Leave if self.top().search.is_some() => self.clear_search(),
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

    /// Whether characters are the text of a search and not keys.
    pub fn is_typing(&self) -> bool {
        self.help.is_none() && self.top().search.is_some()
    }

    /// Adds to the text of the search on the page that is shown, and looks once for all of it.
    pub fn type_text(&mut self, text: &str) {
        self.edit(|before| before.push_str(text));
    }

    /// Takes the last character away, as a person sees it.
    pub fn erase(&mut self) {
        self.edit(|text| text.truncate(text::without_last(text).len()));
    }

    /// Another text shows its matches from the first one on.
    fn edit(&mut self, change: impl FnOnce(&mut String)) {
        if let Some(search) = &mut self.top_mut().search {
            change(&mut search.text);
            search.left = None;
            self.narrow();
        }
    }

    /// Asks again for the overview, and for the top page if its answer can change, or for what a
    /// search on the overview looks through. Does nothing while a refresh is running.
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
        if self.pages().any(|page| page.looks_with(load)) {
            return self.arrive(load, answer, now);
        }
        if let Ok(Answer::Overview(overview)) = &answer {
            let histories = self.nested.iter_mut();
            for page in histories.filter(|page| page.query == Query::History) {
                page.header = rows::history_header(&overview.head);
            }
        }
        let failed = answer.is_err();
        let error = self.show(load, answer, now);

        let Some(refresh) = &mut self.refresh else {
            // Only the functions of a file fail without a word on their page.
            self.error = error.or(self.error.take());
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
        let home = self.home.as_deref();
        let waits = |page: &&mut Page| page.waits_for(load);
        if let Some(page) = self.nested.iter_mut().find(waits) {
            let error = page.receive(load, answer, home, now.unix, self.body);
            let overview = self.overview.overview();
            page.arrange(overview, self.recent_commits, now.unix, self.body);
            page.narrow(None, self.body);
            return error;
        }
        let mut first_screen = iter::once(&mut self.overview).chain(&mut self.everything);
        let page = first_screen.find(waits)?;
        let error = page.receive(load, answer, home, now.unix, self.body);
        self.gather(now.unix);
        self.overview.narrow(self.everything.as_ref(), self.body);
        for page in &mut self.nested {
            let overview = self.overview.overview();
            page.arrange(overview, self.recent_commits, now.unix, self.body);
            page.narrow(None, self.body);
        }
        error
    }

    /// Puts together what a search on the first screen looks through, from the two answers it needs.
    ///
    /// While one of the two is asked again, the rows stay. A file that was just added to the index
    /// is not untracked in the one answer any more and not tracked in the other one yet, so its row
    /// would go and take the selection with it.
    fn gather(&mut self, now: Timestamp) {
        let Some(everything) = &mut self.everything else {
            return;
        };
        let is_waiting = self.overview.load.is_some() || everything.load.is_some();
        let has_rows = everything.list.rows.iter().any(is_item);
        if is_waiting && has_rows {
            return;
        }
        if let (State::Overview(overview), State::Contents(contents)) =
            (&self.overview.state, &everything.state)
        {
            everything.list.rows = rows::everything(overview, contents, self.home.as_deref(), now);
        }
    }

    /// Looks again for what is typed on the page that is shown.
    fn narrow(&mut self) {
        match self.nested.last_mut() {
            Some(page) => page.narrow(None, self.body),
            None => self.overview.narrow(self.everything.as_ref(), self.body),
        }
    }

    /// Lets a person type into the page that is shown. A diff has nothing to find.
    fn start_search(&mut self, now: Now) -> Vec<Effect> {
        let top = self.top();
        if self.help.is_some() || top.search.is_some() || matches!(top.query, Query::Diff(_)) {
            return vec![];
        }
        self.toast = None;
        let body = self.body;
        self.top_mut().start_search(body);
        if !self.nested.is_empty() {
            return vec![];
        }
        let everything = Page::new(Query::Contents, vec![], now);
        self.everything.insert(everything).ask(&mut self.loads)
    }

    fn clear_search(&mut self) {
        let body = self.body;
        self.top_mut().clear_search(body);
        if self.nested.is_empty() {
            self.everything = None;
        }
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
            page.waits_for(load)
                || page.looks_with(load)
                || matches!(&page.state, State::Diff(diff) if diff.load == load)
        })
    }

    /// When the screen changes next without an event.
    pub fn deadline(&self, now: Now) -> Option<Instant> {
        let toast = self.toast.as_ref().map(|toast| toast.until);
        let loading = match self.top().state {
            State::Loading { shows_at } => Some(shows_at),
            _ => None,
        };
        let looking = self.looking().map(|looking| looking.shows_at);
        let times = toast.into_iter().chain(loading).chain(looking);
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
        let looking = self.looking();
        let looking = looking.filter(|looking| looking.shows_at <= now.instant);
        // An error can stay for long, and would hide that the key has done something.
        let message = toast
            .map(|toast| &toast.text)
            .or(looking.map(|looking| &looking.note))
            .or(self.error.as_ref());
        let footer = |hints| message.map_or(Footer::Hints(hints), Footer::Message);
        if let Some(list) = &self.help {
            return View {
                repository: &self.repository,
                nested: true,
                header: &self.keys.header,
                search: None,
                rows: &list.rows,
                selected: None,
                top: list.top,
                footer: footer(&self.hints.list),
            };
        }
        let hints = match &page.search {
            Some(_) => &self.hints.typing,
            None if matches!(page.query, Query::Diff(_)) => &self.hints.diff,
            None if nested => &self.hints.nested,
            None => &self.hints.first_page,
        };
        let list = page.shown();
        let everything = self.everything.as_ref().filter(|_| !nested);
        let search = page.search.as_ref().map(|search| Typed {
            text: &search.text,
            matches: page.count_matches(everything),
        });
        View {
            repository: &self.repository,
            nested,
            header: &page.header,
            search,
            rows: if page.is_early(now) { &[] } else { &list.rows },
            selected: list.index(),
            top: list.top,
            footer: footer(hints),
        }
    }

    fn pages(&self) -> impl Iterator<Item = &Page> {
        iter::once(&self.overview)
            .chain(&self.everything)
            .chain(&self.nested)
    }

    fn pages_mut(&mut self) -> impl Iterator<Item = &mut Page> {
        iter::once(&mut self.overview)
            .chain(&mut self.everything)
            .chain(&mut self.nested)
    }

    fn top(&self) -> &Page {
        self.nested.last().unwrap_or(&self.overview)
    }

    fn top_mut(&mut self) -> &mut Page {
        self.nested.last_mut().unwrap_or(&mut self.overview)
    }

    /// What the person still waits for after `H`. On another page or row, or on the list of keys, they do
    /// something else by now, and from a page that opens Left would not lead back to the row they asked about.
    fn looking(&self) -> Option<&Looking> {
        let page = self.top();
        let looking = page.looking.as_ref().filter(|_| self.help.is_none())?;
        (looking.row == page.shown().selected).then_some(looking)
    }

    /// The rows that the keys and the mouse act on.
    fn list(&self) -> &List {
        self.help.as_ref().unwrap_or(self.top().shown())
    }

    /// The same, with the number of rows that are on the screen.
    fn list_mut(&mut self) -> (&mut List, usize) {
        let top = self.nested.last_mut().unwrap_or(&mut self.overview);
        let height = top.height(self.body);
        match &mut self.help {
            Some(list) => (list, usize::from(self.body.height)),
            None => (top.shown_mut(), height),
        }
    }

    fn say(&mut self, text: impl AsRef<str>, now: Now) {
        self.toast = Some(Toast {
            text: Span::new(Role::Dim, text),
            until: now.instant + TOAST_LASTS,
        });
    }

    fn click(&mut self, y: u16, now: Now) -> Vec<Effect> {
        // The rows are at the bottom of the body. Without a header a search has the line above them.
        let bottom = usize::from(self.body.bottom());
        let (list, height) = self.list_mut();
        let first = bottom - height;
        if !(first..bottom).contains(&usize::from(y)) {
            return vec![];
        }
        let index = list.top + usize::from(y) - first;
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
        let open = self.list().item().and_then(|item| item.open.clone());
        open.map_or(vec![], |open| self.follow(open, None, now))
    }

    fn open_history(&mut self, now: Now) -> Vec<Effect> {
        match self.way_to_history() {
            None => vec![],
            Some(Way::Open(open)) => self.follow(open, None, now),
            Some(Way::Ask(origin)) => self.look_for(Query::HistoryOf(origin), now),
        }
    }

    /// None also while the list of keys is open.
    fn way_to_history(&self) -> Option<Way> {
        if self.help.is_some() {
            return None;
        }
        let page = self.top();
        let below = self.nested.iter().nth_back(1);
        let overview = self.overview.overview();
        let place = Place {
            page: &page.query,
            below: below.map(|page| &page.query),
            row: page.shown().item(),
            line: page.line(),
            work_tree: overview.map(|overview| overview.work_tree.as_path()),
        };
        place.way()
    }

    /// Asks git where a history is, unless that is on its way already.
    fn look_for(&mut self, query: Query, now: Now) -> Vec<Effect> {
        let looking = self.top().looking.as_ref();
        if looking.is_some_and(|looking| looking.query == query) {
            return vec![];
        }
        // It can be about another row, such as why that one has no history.
        self.toast = None;
        let load = self.loads.next();
        let page = self.top_mut();
        page.looking = Some(Looking {
            load,
            query: query.clone(),
            row: page.shown().selected.clone(),
            note: Span::new(Role::Dim, "Looking for the history…"),
            shows_at: now.instant + LOOKING_SHOWS_AFTER,
        });
        vec![Effect::Load {
            load,
            query,
            shown: None,
        }]
    }

    /// Takes the answer to `look_for`. It opens something only if the person still waits for it.
    fn arrive(&mut self, load: LoadId, answer: Result<Answer, GitError>, now: Now) -> Vec<Effect> {
        let is_awaited = self.looking().is_some_and(|looking| looking.load == load);
        for page in self.pages_mut() {
            page.looking.take_if(|looking| looking.load == load);
        }
        let destination = match answer {
            Ok(Answer::HistoryOf(destination)) => destination,
            Ok(answer) => unreachable!("where a history is was answered with {answer:?}"),
            Err(error) => {
                self.keep_error(in_the_footer(&error));
                return vec![];
            }
        };
        if !is_awaited {
            return vec![];
        }
        let overview = self.overview.overview();
        let changes = overview.map_or(&[][..], |overview| &overview.changes);
        let Arrival { page, message } = Arrival::at(destination, changes);
        let mut effects = vec![];
        if let Some((page, answer)) = page {
            // The page has its answer from the start. So it is never empty, and nothing is asked twice.
            effects = self.follow(page, Some(load), now);
            self.show(load, Ok(answer), now);
        }
        // A page that opens takes away what was said before it.
        if let Some(message) = message {
            self.say(message, now);
        }
        effects
    }

    /// Says at once what no refresh has asked for, until one works. The end of a refresh that is running
    /// already does not take it away.
    fn keep_error(&mut self, error: Span) {
        if let Some(refresh) = &mut self.refresh {
            refresh.error.get_or_insert_with(|| error.clone());
        }
        self.error = Some(error);
    }

    /// Opens the page, or says why there is none. `load` is the one that has the answer to its question,
    /// if it was asked before.
    fn follow(&mut self, open: Open, load: Option<LoadId>, now: Now) -> Vec<Effect> {
        match open {
            Open::Say(text) => {
                self.say(text, now);
                vec![]
            }
            Open::Page { query, header } => {
                // It can be about a row of the page that is left, such as why it does not open.
                self.toast = None;
                let mut page = Page::new(query, header, now);
                page.load = load;
                let effects = page.ask(&mut self.loads);
                self.nested.push(page);
                effects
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

    fn start_refresh(&mut self, announce: bool) -> Vec<Effect> {
        let mut effects = self.overview.ask(&mut self.loads);
        let top = self.nested.last_mut().or(self.everything.as_mut());
        if let Some(top) = top.filter(|top| top.can_change()) {
            effects.extend(top.ask(&mut self.loads));
        }
        let loads = effects.iter().filter_map(|effect| match effect {
            Effect::Load { load, .. } => Some(*load),
            Effect::Copy(_) | Effect::Quit => None,
        });
        self.refresh = Some(Refresh {
            waiting: loads.collect(),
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
    /// Only on the page of a file.
    functions: Option<Functions>,
    /// While it is open.
    search: Option<Search>,
    /// After `H`, until git has said where the history is.
    looking: Option<Looking>,
}

/// A question about where the history of a row is. It belongs to the page of the row, so that leaving the
/// page drops it.
struct Looking {
    load: LoadId,
    query: Query,
    /// The one that was selected. None on a diff without a line.
    row: Option<RowId>,
    /// What the footer says from `shows_at` on.
    note: Span,
    shows_at: Instant,
}

enum State {
    /// No answer yet. The page itself shows from `shows_at` on.
    Loading {
        shows_at: Instant,
    },
    /// The first load failed, and the rows say why.
    Failed,
    Ready,
    /// The search needs these two answers together, also when only one of them is new.
    Overview(Overview),
    Contents(Contents),
    /// The rows of the page come from the overview and the functions as well.
    File {
        commits: Vec<FileCommit>,
        /// What a search looks through. The page itself leaves out the older commits.
        everything: Vec<Row>,
    },
    Diff(Diff),
}

/// The functions of a file. They start together with its commits and come before or after them.
struct Functions {
    query: Query,
    known: rows::Functions,
    load: Option<LoadId>,
    /// Why they could not be read, until the footer has it. The page has no place for it.
    error: Option<Span>,
}

impl Functions {
    /// None on every page but that of a file.
    fn on_the_page_of(query: &Query) -> Option<Self> {
        let Query::File { path, committed_as } = query else {
            return None;
        };
        Some(Self {
            query: Query::Functions {
                path: path.clone(),
                committed_as: committed_as.clone(),
            },
            known: rows::Functions::default(),
            load: None,
            error: None,
        })
    }

    fn receive(&mut self, answer: Result<Answer, GitError>) {
        self.load = None;
        self.error = None;
        match answer {
            Ok(Answer::Functions(functions)) => {
                self.known = rows::Functions::Known(functions);
            }
            Ok(answer) => unreachable!("the functions of a file were answered with {answer:?}"),
            Err(error) => {
                if let rows::Functions::Unknown = self.known {
                    self.known = rows::Functions::Failed;
                }
                self.error = Some(in_the_footer(&error));
            }
        }
    }
}

#[derive(Default)]
struct Search {
    text: String,
    /// What the text leaves of the rows. None while no word is typed: the page then shows them all.
    left: Option<List>,
}

impl Page {
    fn new(query: Query, header: Vec<Span>, now: Now) -> Self {
        Self {
            functions: Functions::on_the_page_of(&query),
            query,
            header,
            list: List::new(rows::loading()),
            state: State::Loading {
                shows_at: now.instant + LOADING_SHOWS_AFTER,
            },
            load: None,
            search: None,
            looking: None,
        }
    }

    fn overview(&self) -> Option<&Overview> {
        match &self.state {
            State::Overview(overview) => Some(overview),
            _ => None,
        }
    }

    /// The selected line of a diff.
    fn line(&self) -> Option<DiffLine> {
        let State::Diff(diff) = &self.state else {
            return None;
        };
        // The lines of the patch are the only rows of a diff that can be selected.
        let above = self.list.rows[..self.list.index()?].iter();
        rows::diff_line(&diff.patch, above.filter(|row| is_item(row)).count())
    }

    /// The rows on the screen: all of them, or what a search leaves.
    fn shown(&self) -> &List {
        let left = self.search.as_ref().and_then(|search| search.left.as_ref());
        left.unwrap_or(&self.list)
    }

    fn shown_mut(&mut self) -> &mut List {
        let left = self.search.as_mut().and_then(|search| search.left.as_mut());
        left.unwrap_or(&mut self.list)
    }

    /// How many rows fit into `body`. A search is in the header, or in the first line of a body that has
    /// no header above it.
    fn height(&self, body: Rect) -> usize {
        let takes_a_line = self.search.is_some() && body.y == 0;
        usize::from(body.height).saturating_sub(usize::from(takes_a_line))
    }

    fn settle(&mut self, body: Rect) {
        let height = self.height(body);
        self.list.settle(height);
        self.shown_mut().settle(height);
    }

    /// Looks for what is typed in the rows of `everything`, or else in those of the page. The
    /// selected row stays selected if it is still there.
    fn narrow(&mut self, everything: Option<&Page>, body: Rect) {
        let height = self.height(body);
        let Some(rows) = self.matches(everything) else {
            return;
        };
        let Some(search) = &mut self.search else {
            return;
        };
        match &mut search.left {
            Some(left) => left.replace_in_place(rows, height),
            None => {
                let mut left = List::new(rows);
                left.settle(height);
                search.left = Some(left);
            }
        }
    }

    /// None while no word is typed.
    fn matches(&self, everything: Option<&Page>) -> Option<Vec<Row>> {
        let words = Words::new(&self.search.as_ref()?.text);
        if words.is_empty() {
            return None;
        }
        // Without an answer the rows say that it is loading or why it failed.
        let mut pages = iter::once(self).chain(everything);
        if let Some(page) = pages.find(|page| !page.is_answered()) {
            return Some(page.list.rows.clone());
        }
        let left = search::narrow(everything.unwrap_or(self).searched(), &words);
        Some(if left.is_empty() {
            rows::no_match()
        } else {
            left
        })
    }

    /// How many rows the search leaves. None while no word is typed, or while an answer is missing that
    /// can bring more.
    fn count_matches(&self, everything: Option<&Page>) -> Option<usize> {
        let left = self.search.as_ref()?.left.as_ref()?;
        let mut pages = iter::once(self).chain(everything);
        let is_complete = pages.all(|page| page.is_answered() && !page.lacks_functions());
        is_complete.then(|| left.rows.iter().filter(|row| is_item(row)).count())
    }

    /// Whether git still has to say which functions the file has.
    fn lacks_functions(&self) -> bool {
        let functions = self.functions.as_ref();
        functions.is_some_and(|functions| matches!(functions.known, rows::Functions::Unknown))
    }

    fn searched(&self) -> &[Row] {
        match &self.state {
            State::File { everything, .. } => everything,
            _ => &self.list.rows,
        }
    }

    /// No row moves, unless the search takes the line of the selected one.
    fn start_search(&mut self, body: Rect) {
        let before = self.height(body);
        self.search = Some(Search::default());
        if self.height(body) < before {
            self.settle(body);
        }
    }

    /// Shows all rows again. The selected one stays selected if it is among them, or else the one
    /// from before is selected again. Rows move only to bring the selected one into sight.
    fn clear_search(&mut self, body: Rect) {
        let during = self.height(body);
        let Some(search) = self.search.take() else {
            return;
        };
        let height = self.height(body);
        // A line that the search had in the body is above the rows, so one more shows there.
        let top = self.list.top.saturating_sub(height - during);
        self.list.scroll_to(top, height);
        let Some(selected) = search.left.and_then(|left| left.selected) else {
            return;
        };
        let before = self.list.index();
        if let Some(index) = self.list.same_thing(&selected) {
            self.list.selected = self.list.rows[index].id().cloned();
        }
        // Not always: below a row that stays selected, functions can have arrived meanwhile.
        if self.list.index() != before || !self.list.is_in_sight(height) {
            self.list.settle(height);
        }
    }

    /// Takes what git answered. Returns the error that the page itself does not show.
    fn receive(
        &mut self,
        load: LoadId,
        answer: Result<Answer, GitError>,
        home: Option<&Path>,
        now: Timestamp,
        body: Rect,
    ) -> Option<Span> {
        if self.load != Some(load)
            && let Some(functions) = &mut self.functions
        {
            functions.receive(answer);
            return self.take_error_of_functions();
        }
        self.load = None;
        let is_first = !self.is_answered();
        match answer {
            Ok(answer) => {
                if let Some(rows) = self.take(load, answer, home, now) {
                    let height = self.height(body);
                    self.list.replace(rows, height);
                    if is_first && self.is_diff_of_a_function() {
                        self.list.show_first_change(height);
                    }
                    // A line is selected because there are lines now, and not because the person went there.
                    if let Some(looking) = &mut self.looking {
                        looking.row = looking.row.take().or(self.list.selected.clone());
                    }
                }
                self.take_error_of_functions()
            }
            Err(error) => self.fail(&error),
        }
    }

    /// Such a diff has the whole function, and in a long one the change can be far below.
    fn is_diff_of_a_function(&self) -> bool {
        match &self.query {
            Query::Diff(target) => matches!(target.range, DiffRange::Function { .. }),
            _ => false,
        }
    }

    /// Why there are no functions, once the page has commits. Without them its rows say why, and it is
    /// most likely the same.
    fn take_error_of_functions(&mut self) -> Option<Span> {
        let is_answered = self.is_answered();
        let functions = self.functions.as_mut().filter(|_| is_answered)?;
        functions.error.take()
    }

    /// Asks for what the page shows, except for what is still on its way. Its own query comes last.
    fn ask(&mut self, loads: &mut Loads) -> Vec<Effect> {
        let mut effects = vec![];
        if let Some(functions) = &mut self.functions
            && functions.load.is_none()
        {
            let load = loads.next();
            functions.load = Some(load);
            effects.push(Effect::Load {
                load,
                query: functions.query.clone(),
                shown: None,
            });
        }
        if self.load.is_none() {
            let load = loads.next();
            self.load = Some(load);
            effects.push(Effect::Load {
                load,
                query: self.query.clone(),
                shown: match &self.state {
                    State::Diff(diff) => Some(Arc::clone(&diff.patch)),
                    _ => None,
                },
            });
        }
        effects
    }

    fn waits_for(&self, load: LoadId) -> bool {
        let functions = self.functions.as_ref();
        let loads = [self.load, functions.and_then(|functions| functions.load)];
        loads.contains(&Some(load))
    }

    /// The answer is not for the page itself, so this is not a part of `waits_for`.
    fn looks_with(&self, load: LoadId) -> bool {
        self.looking
            .as_ref()
            .is_some_and(|looking| looking.load == load)
    }

    /// Too early to say that it is loading.
    fn is_early(&self, now: Now) -> bool {
        matches!(self.state, State::Loading { shows_at } if now.instant < shows_at)
    }

    /// Whether the rows are those of an answer.
    fn is_answered(&self) -> bool {
        !matches!(self.state, State::Loading { .. } | State::Failed)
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
            | Query::FileCommits { .. }
            | Query::Functions { .. }
            | Query::Function { .. }
            | Query::Branch(_)
            | Query::Worktree(_) => true,
            Query::HistoryOf(_) => unreachable!("it leads to a page and is none"),
            Query::Commit(_) => false,
            Query::Diff(target) => match target.range {
                DiffRange::Uncommitted { .. } | DiffRange::Untracked { .. } => true,
                DiffRange::Commit(_) | DiffRange::Between { .. } | DiffRange::Function { .. } => {
                    false
                }
            },
        }
    }

    /// Puts the rows of a file together, whenever one of the answers they come from is new.
    fn arrange(
        &mut self,
        overview: Option<&Overview>,
        recent_commits: usize,
        now: Timestamp,
        body: Rect,
    ) {
        let height = self.height(body);
        if let (
            Query::File { path, committed_as },
            Some(functions),
            State::File {
                commits,
                everything,
            },
        ) = (&self.query, &self.functions, &mut self.state)
        {
            let file = rows::File {
                path,
                committed_as,
                commits,
                functions: &functions.known,
            };
            let rows = rows::file(&file, overview, recent_commits, now);
            *everything = rows.everything;
            self.list.replace_in_place(rows.shown, height);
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
            (Query::Overview, Answer::Overview(overview)) => {
                let page = rows::overview(&overview, home, now);
                self.state = State::Overview(overview);
                self.header = page.header;
                return Some(page.rows);
            }
            (Query::Contents, Answer::Contents(contents)) => {
                self.state = State::Contents(contents);
                return None;
            }
            (Query::File { .. }, Answer::File(commits)) => {
                self.state = State::File {
                    commits,
                    everything: vec![],
                };
                return None;
            }
            (Query::FileCommits { .. }, Answer::File(commits)) => rows::Page {
                header: mem::take(&mut self.header),
                rows: rows::file_commits(&commits, now),
            },
            (Query::Function { path, .. }, Answer::Function(detail)) => {
                rows::function(path, &detail, now)
            }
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
        if self.is_answered() {
            return Some(in_the_footer(error));
        }
        self.state = State::Failed;
        self.list = List::new(rows::failure(error));
        None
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

    /// The row with this id, or else one of the same file in another list of files.
    fn same_thing(&self, id: &RowId) -> Option<usize> {
        let row = |is_it: &dyn Fn(&RowId) -> bool| {
            let mut rows = self.rows.iter();
            rows.position(|row| row.id().is_some_and(is_it))
        };
        row(&|other| other == id).or_else(|| row(&|other| other.is_same_file(id)))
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
        // The first item can be below the screen after `up` has scrolled past it.
        let unseen = match self.item_before(index) {
            None => (index + 1 + margin(height)).saturating_sub(self.top + height),
            Some(_) => 0,
        };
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

    /// As `replace`, but a row that is new below the selected one is not brought into sight, because that
    /// would move all others.
    fn replace_in_place(&mut self, rows: Vec<Row>, height: usize) {
        let (before, top) = (self.index(), self.top);
        self.replace(rows, height);
        if before.is_some() && self.index() == before {
            self.scroll_to(top, height);
        }
    }

    /// Selects the first added or removed line and shows what comes below it, unless that line is on the
    /// screen already.
    fn show_first_change(&mut self, height: usize) {
        let change = self.rows.iter().position(|row| row.tint.is_some());
        if let Some(change) = change.filter(|change| *change >= self.top + height) {
            self.scroll_to(change.saturating_sub(LINES_ABOVE_CHANGE), height);
            self.select(change, height);
        }
    }

    /// Whether the selected row is on the screen.
    fn is_in_sight(&self, height: usize) -> bool {
        let screen = self.top..self.top + height;
        self.index().is_some_and(|index| screen.contains(&index))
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

fn in_the_footer(error: &GitError) -> Span {
    Span::new(Role::Error, text::one_line(&error.to_string()))
}

fn is_item(row: &Row) -> bool {
    row.item().is_some()
}

/// Where the diff of a function opens further down. Every other diff has as many around a change.
const LINES_ABOVE_CHANGE: usize = 3;

/// The rows to keep in sight beyond the selection. A screen of one or two rows has no room.
fn margin(height: usize) -> usize {
    usize::from(height >= 3)
}
