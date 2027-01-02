//! Answers to rows: what each page shows.

use std::{
    collections::{BTreeMap, HashMap},
    fmt::Display,
    path::{Path, PathBuf},
    rc::Rc,
    slice,
};

use crate::{
    git::GitError,
    keys::Group,
    model::{
        Branch, BranchDetail, ChangeKind, ChangedFile, Churn, Commit, CommitDetail, Contents,
        DiffLine, DiffRange, DiffTarget, Divergence, FileCommit, FileName, Function,
        FunctionDetail, Head, LineKind, Lineage, Overview, Patch, PatchLine, Query, RefLabel,
        RepoPath, SeenFunction, Sha, Standing, SyntaxSpans, Timestamp, Worktree, WorktreeDetail,
        WorktreeState,
    },
    search::Known,
    text,
    theme::{Role, Tint},
};

/// Text with a role. Its text is always clean, so a control character from git cannot reach
/// the terminal through a row, a header or the footer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    text: String,
    pub role: Role,
    /// Differs from the line it is paired with.
    pub changed: bool,
}

impl Span {
    pub fn new(role: Role, text: impl AsRef<str>) -> Self {
        Self {
            text: text::clean(text.as_ref()),
            role,
            changed: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub left: Vec<Span>,
    /// Kept at the right edge.
    pub right: Vec<Span>,
    pub tint: Option<Tint>,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A section heading. Tab goes to the first item after it.
    Heading,
    /// The first line of a hunk. Tab treats it like a heading.
    Hunk,
    Text,
    /// The only kind that can be selected. Copies of a row share it.
    Item(Rc<Item>),
}

impl Kind {
    fn of(item: Item) -> Self {
        Self::Item(Rc::new(item))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: RowId,
    pub open: Option<Open>,
    pub copy: Option<String>,
    /// None for a row that no search finds.
    pub known: Option<Known>,
}

/// What a row stands for. Two answers to the same query give the same thing the same id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowId {
    /// One path can be in two lists, such as deleted in the index and untracked on disk.
    File {
        path: RepoPath,
        list: FileList,
    },
    Commit(Sha),
    AllCommits,
    /// `nth` counts those of the same name above it in the file. Its lines change with every edit
    /// further up.
    Function {
        name: String,
        nth: usize,
    },
    Branch(String),
    Worktree(PathBuf),
    /// A diff line, by the old side, because an edit moves only the new side. `added` counts
    /// the added lines before the old line `old`, from 1; it is 0 for the old line itself.
    Line {
        old: u32,
        added: u32,
    },
}

impl RowId {
    /// Whether both stand for one path, in whichever list of files.
    pub fn is_same_file(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File { path, .. }, Self::File { path: other, .. }) => path == other,
            _ => false,
        }
    }
}

/// Which files a row is one of. It follows from the range of the file's diff, but leaves out
/// the commits: they change when a commit is added, and the row still stands for the same file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileList {
    Uncommitted,
    Untracked,
    Committed,
    /// All that are there now, changed or not. The row has no diff of its own.
    Everything,
}

impl FileList {
    fn of(range: &DiffRange) -> Self {
        match range {
            DiffRange::Uncommitted { .. } => Self::Uncommitted,
            DiffRange::Untracked { .. } => Self::Untracked,
            DiffRange::Commit(_) | DiffRange::Between { .. } | DiffRange::Function { .. } => {
                Self::Committed
            }
        }
    }
}

/// What Right does on a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Open {
    Page {
        query: Query,
        header: Vec<Span>,
    },
    /// There is no page to open, and this is why.
    Say(String),
}

/// What a page shows: the text after the repository's name, and the rows.
pub struct Page {
    pub header: Vec<Span>,
    pub rows: Vec<Row>,
}

impl Row {
    fn text(left: Vec<Span>) -> Self {
        Self {
            left,
            right: vec![],
            tint: None,
            kind: Kind::Text,
        }
    }

    fn blank() -> Self {
        Self::text(vec![])
    }

    fn heading(title: impl AsRef<str>, count: Option<usize>) -> Self {
        let mut left = vec![Span::new(Role::Heading, title)];
        if let Some(count) = count {
            left.push(Span::new(Role::Dim, format!(" {count}")));
        }
        Self {
            kind: Kind::Heading,
            ..Self::text(left)
        }
    }

    /// This heading above `count` of its rows. What else it says is about all of them, so it goes.
    pub fn counting(&self, count: usize) -> Self {
        let title = self.left.first().map_or("", Span::text);
        Self::heading(title, Some(count))
    }

    pub fn id(&self) -> Option<&RowId> {
        match &self.kind {
            Kind::Item(item) => Some(&item.id),
            Kind::Heading | Kind::Hunk | Kind::Text => None,
        }
    }

    pub fn item(&self) -> Option<&Item> {
        match &self.kind {
            Kind::Item(item) => Some(item),
            Kind::Heading | Kind::Hunk | Kind::Text => None,
        }
    }
}

pub fn loading() -> Vec<Row> {
    vec![message(Role::Dim, "Loading…")]
}

pub fn no_match() -> Vec<Row> {
    vec![message(Role::Dim, "Nothing matches")]
}

/// Every action beside its keys, in columns that are the same for all groups.
pub fn keys(groups: &[Group]) -> Page {
    let actions = groups.iter().flat_map(|group| &group.actions);
    let widest = actions.map(|(keys, _)| text::width(keys)).max();
    let widest = widest.unwrap_or(0);
    let mut rows = vec![];
    for group in groups {
        if !rows.is_empty() {
            rows.push(Row::blank());
        }
        rows.push(Row::heading(group.title, None));
        rows.extend(group.actions.iter().map(|(keys, action)| {
            let padding = " ".repeat(widest - text::width(keys));
            message(Role::Plain, &format!("{keys}{padding}   {action}"))
        }));
    }
    Page {
        header: header("KEYS", vec![]),
        rows,
    }
}

pub fn failure(error: &GitError) -> Vec<Row> {
    let lines = error.to_string();
    lines
        .lines()
        .map(|line| message(Role::Error, line))
        .collect()
}

fn message(role: Role, text: &str) -> Row {
    Row::text(vec![Span::new(role, format!("  {text}"))])
}

pub fn overview(overview: &Overview, home: Option<&Path>, now: Timestamp) -> Page {
    let mut rows = change_rows(&overview.changes, &overview.work_tree);

    rows.push(Row::blank());
    rows.push(Row::heading("COMMITS", Some(overview.commit_total)));
    rows.extend(overview.recent.iter().map(|commit| commit_row(commit, now)));
    if overview.commit_total > 0 {
        rows.push(all_commits_row(
            overview.commit_total,
            Query::History,
            history_header(&overview.head),
        ));
    }

    rows.push(Row::blank());
    rows.extend(branch_rows(&overview.branches, now));

    rows.push(Row::blank());
    rows.extend(worktree_rows(&overview.worktrees, home, now));

    Page {
        header: overview_header(overview),
        rows,
    }
}

/// What a search on the first screen looks through: every file that is there now, every commit of
/// HEAD, and the branches and worktrees of the overview.
pub fn everything(
    overview: &Overview,
    contents: &Contents,
    home: Option<&Path>,
    now: Timestamp,
) -> Vec<Row> {
    let mut rows = every_file(&overview.changes, &contents.tracked);
    rows.push(Row::heading("COMMITS", Some(contents.commits.len())));
    rows.extend(history(&contents.commits, now));
    rows.extend(branch_rows(&overview.branches, now));
    rows.extend(worktree_rows(&overview.worktrees, home, now));
    rows
}

/// The tracked files and the untracked ones by path, without those that are deleted on disk.
fn every_file(changes: &[ChangedFile], tracked: &[RepoPath]) -> Vec<Row> {
    // Each with its name in the last commit.
    let mut files: BTreeMap<&RepoPath, &RepoPath> =
        tracked.iter().map(|path| (path, path)).collect();
    // A file that is untracked and also deleted in the index comes second as untracked.
    for file in changes {
        if file.kind == ChangeKind::Deleted {
            files.remove(&file.path);
        } else {
            let committed_as = file.old_path.as_ref().unwrap_or(&file.path);
            files.insert(&file.path, committed_as);
        }
    }
    let mut rows = vec![Row::heading("FILES", Some(files.len()))];
    rows.extend(files.into_iter().map(|(path, old)| any_file_row(path, old)));
    rows
}

/// The page with the history of a file, or why there is none.
pub fn file_page(file: FileName) -> Open {
    let shown = file.path.display();
    // git names a folder only when it is a repository of its own.
    if shown.ends_with('/') {
        return Open::Say("No history here: this is a separate repository".into());
    }
    Open::Page {
        query: Query::File {
            path: file.path,
            committed_as: file.committed_as,
        },
        header: header(&shown, vec![]),
    }
}

/// Opens the history of the file.
fn any_file_row(path: &RepoPath, committed_as: &RepoPath) -> Row {
    let shown = path.display();
    let (folders, name) = split_path(&shown);
    let open = file_page(FileName {
        path: path.clone(),
        committed_as: committed_as.clone(),
    });
    Row {
        kind: Kind::of(Item {
            id: RowId::File {
                path: path.clone(),
                list: FileList::Everything,
            },
            open: Some(open),
            copy: Some(shown.clone()),
            known: Some(Known::by_path(folders, name)),
        }),
        ..Row::text(vec![
            Span::new(Role::Dim, format!("  {folders}")),
            Span::new(Role::Plain, name),
        ])
    }
}

/// All branches, below their heading.
fn branch_rows(branches: &[Branch], now: Timestamp) -> Vec<Row> {
    let mut rows = vec![Row::heading("BRANCHES", Some(branches.len()))];
    let base = branches
        .iter()
        .find(|branch| branch.standing == Standing::Base);
    let base = base.map(|branch| branch.name.as_str());
    rows.extend(branches.iter().map(|branch| branch_row(branch, base, now)));
    rows
}

/// All worktrees, below their heading.
fn worktree_rows(worktrees: &[Worktree], home: Option<&Path>, now: Timestamp) -> Vec<Row> {
    let mut rows = vec![Row::heading("WORKTREES", Some(worktrees.len()))];
    let worktrees = worktrees.iter();
    rows.extend(worktrees.map(|worktree| worktree_row(worktree, home, now)));
    rows
}

/// The files of `work_tree` that differ from its last commit, below their heading.
fn change_rows(files: &[ChangedFile], work_tree: &Path) -> Vec<Row> {
    let mut rows = vec![Row::heading("CHANGES", Some(files.len()))];
    rows.extend(files.iter().map(|file| {
        let work_tree = work_tree.to_owned();
        let range = match file.kind {
            ChangeKind::Untracked => DiffRange::Untracked { work_tree },
            _ => DiffRange::Uncommitted { work_tree },
        };
        file_row(file, range)
    }));
    rows
}

fn overview_header(overview: &Overview) -> Vec<Span> {
    let mut header = match &overview.head {
        Head::Branch { name, upstream } => {
            let mut spans = vec![Span::new(Role::Current, name)];
            if let Some(Divergence { ahead, behind }) = upstream {
                spans.push(Span::new(Role::Dim, format!(" ↑{ahead}")));
                if *behind > 0 {
                    spans.push(Span::new(Role::Dim, format!(" ↓{behind}")));
                }
            }
            spans
        }
        Head::Detached { short } => vec![
            Span::new(Role::Dim, "detached "),
            Span::new(Role::Current, short),
        ],
    };
    let files = count(overview.changes.len(), "file");
    header.push(Span::new(Role::Plain, format!("   {files}  ")));
    header.extend(total_churn(&overview.changes));
    header
}

/// Leads from the newest commits to a page with all of them.
fn all_commits_row(total: usize, query: Query, header: Vec<Span>) -> Row {
    let total = count(total, "commit");
    Row {
        kind: Kind::of(Item {
            id: RowId::AllCommits,
            open: Some(Open::Page { query, header }),
            copy: None,
            known: None,
        }),
        ..Row::text(vec![Span::new(Role::Dim, format!("    all {total} ›"))])
    }
}

/// The history is asked without a name, so its header comes from the overview.
pub fn history_header(head: &Head) -> Vec<Span> {
    let name = match head {
        Head::Branch { name, .. } => name,
        Head::Detached { short } => short,
    };
    header(format!("COMMITS  {name}"), vec![])
}

pub fn history(commits: &[Commit], now: Timestamp) -> Vec<Row> {
    commits
        .iter()
        .map(|commit| commit_row(commit, now))
        .collect()
}

/// What is known about the functions of a file.
#[derive(Default)]
pub enum Functions {
    /// git has not answered yet.
    #[default]
    Unknown,
    /// git could not read them.
    Failed,
    /// Also if there are none.
    Known(Vec<SeenFunction>),
}

/// What the page of a file is about, beside the overview.
pub struct File<'a> {
    pub path: &'a RepoPath,
    pub committed_as: &'a RepoPath,
    pub commits: &'a [FileCommit],
    pub functions: &'a Functions,
}

pub struct FileRows {
    pub shown: Vec<Row>,
    /// With every commit, for a search.
    pub everything: Vec<Row>,
}

/// The change of a file that is not committed, its commits and its functions. Above functions
/// only the newest commits show, and a row that leads to all of them.
pub fn file(
    file: &File,
    overview: Option<&Overview>,
    recent_commits: usize,
    now: Timestamp,
) -> FileRows {
    let changes = overview.map_or(vec![], |overview| {
        let change = change_of(file.path, &overview.changes).map(slice::from_ref);
        change.map_or(vec![], |change| change_rows(change, &overview.work_tree))
    });
    let mut commits = file_commits(file.commits, now);
    let functions = match file.functions {
        Functions::Known(functions) if !functions.is_empty() => function_rows(file, functions),
        _ => vec![],
    };
    let heading = Row::heading("COMMITS", Some(commits.len()));
    let everything = [&changes, slice::from_ref(&heading), &commits, &functions].concat();

    let instead_of_older_ones = match file.functions {
        _ if commits.is_empty() => vec![message(Role::Dim, "This file has no commit yet")],
        Functions::Known(functions) if functions.is_empty() => vec![],
        Functions::Unknown if commits.len() <= recent_commits => vec![],
        // Functions would take the older ones away again, and with them maybe the selected one.
        Functions::Unknown => loading(),
        Functions::Known(_) | Functions::Failed => vec![all_commits_of(file)],
    };
    if !instead_of_older_ones.is_empty() {
        commits.truncate(recent_commits);
        commits.extend(instead_of_older_ones);
    }
    commits.insert(0, heading);
    FileRows {
        shown: sections([changes, commits, functions]),
        everything,
    }
}

/// With a blank row between those that are not empty.
fn sections(sections: impl IntoIterator<Item = Vec<Row>>) -> Vec<Row> {
    let mut rows = vec![];
    for section in sections.into_iter().filter(|section| !section.is_empty()) {
        if !rows.is_empty() {
            rows.push(Row::blank());
        }
        rows.extend(section);
    }
    rows
}

fn all_commits_of(file: &File) -> Row {
    let query = Query::FileCommits {
        path: file.path.clone(),
        committed_as: file.committed_as.clone(),
    };
    let title = format!("COMMITS  {}", file.path.display());
    all_commits_row(file.commits.len(), query, header(title, vec![]))
}

/// All functions of the file, below their heading.
fn function_rows(file: &File, functions: &[SeenFunction]) -> Vec<Row> {
    let mut rows = vec![Row::heading("FUNCTIONS", Some(functions.len()))];
    let first_line = |seen: &SeenFunction| *seen.function.lines.start();
    let largest = functions.iter().map(first_line).max();
    let digits = largest.map_or(0, |line| line.to_string().len());
    let mut above = HashMap::new();
    rows.extend(functions.iter().map(|seen| {
        let name = &seen.function.name;
        let line = first_line(seen);
        let same_name = above.entry(name).or_insert(0);
        let nth = *same_name;
        *same_name += 1;
        let file_name = FileName {
            path: file.path.clone(),
            committed_as: file.committed_as.clone(),
        };
        Row {
            right: vec![Span::new(Role::Dim, format!("line {line:>digits$}"))],
            kind: Kind::of(Item {
                id: RowId::Function {
                    name: name.clone(),
                    nth,
                },
                open: Some(function_page(file_name, seen.clone())),
                copy: Some(format!("{}:{line}", file.path.display())),
                known: Some(Known::by(&[name])),
            }),
            ..Row::text(vec![Span::new(Role::Plain, format!("    {name}"))])
        }
    }));
    rows
}

/// The page with the history of a function of `file`.
pub fn function_page(file: FileName, seen: SeenFunction) -> Open {
    Open::Page {
        header: function_header(&seen.function, &file.path),
        query: Query::Function {
            path: file.path,
            committed_as: file.committed_as,
            seen,
        },
    }
}

/// The path comes last, because a narrow terminal cuts the end.
fn function_header(function: &Function, path: &RepoPath) -> Vec<Span> {
    let place = format!("line {}   {}", function.lines.start(), path.display());
    header(
        format!("FUNCTION  {}", function.name),
        vec![Span::new(Role::Dim, place)],
    )
}

/// The commits that changed a function. Each opens what it did to the function alone. `path` is
/// the file as its page names it, which a rename that is not committed sets apart from the last
/// commit.
pub fn function(path: &RepoPath, detail: &FunctionDetail, now: Timestamp) -> Page {
    let mut rows = vec![Row::heading("COMMITS", Some(detail.commits.len()))];
    rows.extend(detail.commits.iter().map(|found| {
        let commit = &found.commit;
        let target = DiffTarget {
            path: detail.path.clone(),
            old_path: None,
            range: DiffRange::Function {
                tip: detail.tip.clone(),
                lines: detail.function.lines.clone(),
                commit: commit.sha.clone(),
                nth: found.nth,
                own_lines: found.own_lines.clone(),
            },
        };
        commit_row_to(commit, diff_page(target, vec![]), now)
    }));
    Page {
        header: function_header(&detail.function, path),
        rows,
    }
}

/// Also under another name, if the file was renamed since its page was opened. A file that is
/// untracked and also deleted in the index comes second as untracked.
fn change_of<'a>(path: &RepoPath, changes: &'a [ChangedFile]) -> Option<&'a ChangedFile> {
    let now = changes.iter().rfind(|file| file.path == *path);
    now.or_else(|| renamed_from(path, changes))
}

/// The change that gave the file with this name another one.
pub fn renamed_from<'a>(path: &RepoPath, changes: &'a [ChangedFile]) -> Option<&'a ChangedFile> {
    let mut changes = changes.iter();
    changes.rfind(|file| file.old_path.as_ref() == Some(path))
}

/// The commits of one file. Each opens what it did to the file, under the name the file had then.
pub fn file_commits(commits: &[FileCommit], now: Timestamp) -> Vec<Row> {
    let row = |found: &FileCommit| {
        let target = DiffTarget {
            path: found.path.clone(),
            old_path: found.old_path.clone(),
            range: DiffRange::Commit(found.commit.sha.clone()),
        };
        commit_row_to(&found.commit, diff_page(target, vec![]), now)
    };
    commits.iter().map(row).collect()
}

/// `counts` stand in the header until the patch is there and has its own.
fn diff_page(target: DiffTarget, counts: Vec<Span>) -> Open {
    Open::Page {
        header: header(target.path.display(), counts),
        query: Query::Diff(target),
    }
}

fn header(title: impl AsRef<str>, note: Vec<Span>) -> Vec<Span> {
    let mut spans = vec![Span::new(Role::Strong, title)];
    if !note.is_empty() {
        spans.push(Span::new(Role::Plain, "   "));
        spans.extend(note);
    }
    spans
}

/// Opens the page of the commit.
fn commit_row(commit: &Commit, now: Timestamp) -> Row {
    let page = Open::Page {
        query: Query::Commit(commit.sha.clone()),
        header: commit_header(commit, now),
    };
    commit_row_to(commit, page, now)
}

fn commit_row_to(commit: &Commit, open: Open, now: Timestamp) -> Row {
    let mut left = vec![if commit.parents.len() > 1 {
        Span::new(Role::MergeCommit, "  ◆ ")
    } else {
        Span::new(Role::Dim, "  ● ")
    }];
    left.extend(ref_labels(commit));
    left.push(Span::new(Role::Plain, &commit.subject));
    let age = text::short_age(commit.time, now);
    let padding = " ".repeat(4_usize.saturating_sub(text::width(&age)));
    Row {
        right: vec![Span::new(
            Role::Dim,
            format!("{}  {padding}{age}", commit.short),
        )],
        kind: Kind::of(Item {
            id: RowId::Commit(commit.sha.clone()),
            open: Some(open),
            copy: Some(commit.sha.as_str().to_owned()),
            known: Some(Known::by(&[&commit.subject, &commit.author, &commit.body])),
        }),
        ..Row::text(left)
    }
}

fn commit_header(commit: &Commit, now: Timestamp) -> Vec<Span> {
    let age = text::short_age(commit.time, now);
    header(
        format!("COMMIT  {}", commit.short),
        vec![Span::new(Role::Dim, format!("{}  {age}", commit.author))],
    )
}

fn ref_labels(commit: &Commit) -> Vec<Span> {
    let labels = commit.refs.iter().flat_map(|label| {
        let (role, name) = match label {
            RefLabel::Local(name) => (Role::LocalRef, name),
            RefLabel::Remote(name) => (Role::RemoteRef, name),
            RefLabel::Tag(name) => (Role::TagRef, name),
        };
        [
            Span::new(Role::Frame, "["),
            Span::new(role, name),
            Span::new(Role::Frame, "] "),
        ]
    });
    labels.collect()
}

pub fn commit(detail: &CommitDetail, now: Timestamp) -> Page {
    let CommitDetail { commit, files } = detail;
    let mut title = vec![Span::new(Role::Plain, "  ")];
    title.extend(ref_labels(commit));
    title.push(Span::new(Role::Strong, &commit.subject));
    let mut rows = vec![Row::text(title), Row::blank()];
    if !commit.body.is_empty() {
        rows.extend(commit.body.lines().map(|line| message(Role::Plain, line)));
        rows.push(Row::blank());
    }
    let mut heading = Row::heading("FILES", Some(files.len()));
    heading.left.push(Span::new(Role::Plain, "  "));
    heading.left.extend(total_churn(files));
    rows.push(heading);
    let range = DiffRange::Commit(commit.sha.clone());
    rows.extend(files.iter().map(|file| file_row(file, range.clone())));
    Page {
        header: commit_header(commit, now),
        rows,
    }
}

fn branch_row(branch: &Branch, base: Option<&str>, now: Timestamp) -> Row {
    let name = &branch.name;
    let left = vec![
        if branch.current {
            Span::new(Role::Current, format!("  ● {name}"))
        } else {
            Span::new(Role::Plain, format!("    {name}"))
        },
        Span::new(Role::Dim, format!("  {}", branch.subject)),
    ];
    let mut right = match branch.standing {
        Standing::Merged => vec![Span::new(Role::Dim, "merged  ")],
        Standing::Diverged(divergence) => {
            let mut spans = standing_counts(divergence);
            spans.push(Span::new(Role::Dim, "  "));
            spans
        }
        Standing::Base | Standing::NoBase => vec![],
    };
    right.push(Span::new(Role::Dim, text::long_age(branch.time, now)));
    Row {
        right,
        kind: Kind::of(Item {
            id: RowId::Branch(name.clone()),
            open: Some(Open::Page {
                query: Query::Branch(name.clone()),
                header: branch_header(name, branch.standing, base),
            }),
            copy: Some(name.clone()),
            known: Some(Known::by(&[name])),
        }),
        ..Row::text(left)
    }
}

fn standing_counts(Divergence { ahead, behind }: Divergence) -> Vec<Span> {
    vec![
        Span::new(Role::Added, format!("↑{ahead}")),
        Span::new(Role::Dim, format!(" ↓{behind}")),
    ]
}

fn branch_header(name: &str, standing: Standing, base: Option<&str>) -> Vec<Span> {
    let title = match standing {
        Standing::Base => format!("COMMITS  {name}"),
        _ => format!("BRANCH  {name}"),
    };
    header(title, standing_note(standing, base))
}

/// `base` is None when the base is no local branch and the page itself is not loaded yet.
fn standing_note(standing: Standing, base: Option<&str>) -> Vec<Span> {
    let note = match standing {
        Standing::Base | Standing::NoBase => return vec![],
        Standing::Merged => match base {
            Some(base) => format!("merged into {base}"),
            None => "merged".to_owned(),
        },
        Standing::Diverged(Divergence { ahead, behind }) => match base {
            Some(base) => format!("↑{ahead} ↓{behind}  from {base}"),
            None => format!("↑{ahead} ↓{behind}"),
        },
    };
    vec![Span::new(Role::Dim, note)]
}

pub fn branch(detail: &BranchDetail, now: Timestamp) -> Page {
    let BranchDetail { name, lineage } = detail;
    Page {
        header: branch_header(name, lineage.standing, lineage.base.as_deref()),
        rows: lineage_rows(lineage, now),
    }
}

/// The history of the base branch comes without a heading.
fn lineage_rows(lineage: &Lineage, now: Timestamp) -> Vec<Row> {
    let Lineage {
        standing,
        base,
        commits,
        since_base,
    } = lineage;
    let base_title = base.as_deref().unwrap_or("base").to_uppercase();
    let mut rows = match standing {
        Standing::Base => vec![],
        Standing::NoBase => vec![Row::heading("COMMITS", Some(commits.len()))],
        Standing::Merged => vec![Row::heading(format!("ALREADY IN {base_title}"), None)],
        Standing::Diverged(_) => {
            vec![Row::heading("COMMITS ONLY HERE", Some(commits.len()))]
        }
    };
    rows.extend(commits.iter().map(|commit| commit_row(commit, now)));
    if let Standing::Diverged(_) = standing {
        rows.push(Row::blank());
        rows.push(Row::heading(format!("CHANGED SINCE {base_title}"), None));
        // Without a commit in common there is nothing to compare, and only the heading shows.
        if let Some(since_base) = since_base {
            let range = DiffRange::Between {
                old: since_base.merge_base.clone(),
                new: since_base.tip.clone(),
            };
            let files = since_base.files.iter();
            rows.extend(files.map(|file| file_row(file, range.clone())));
        }
    }
    rows
}

fn worktree_row(worktree: &Worktree, home: Option<&Path>, now: Timestamp) -> Row {
    let name = worktree_name(worktree.branch.as_deref());
    let path = short_path(&worktree.path, home);
    let left = vec![
        if worktree.current {
            Span::new(Role::Current, format!("  ● {name}"))
        } else {
            Span::new(Role::Plain, format!("    {name}"))
        },
        Span::new(Role::Dim, format!("  {path}")),
    ];
    let (right, open) = match &worktree.state {
        WorktreeState::Ready {
            changes,
            divergence,
            time,
        } => (
            ready_worktree(*changes, *divergence, *time, now),
            Open::Page {
                query: Query::Worktree(worktree.path.clone()),
                header: worktree_header(name, &worktree.path, home, vec![]),
            },
        ),
        // git calls both missing: a folder that is gone and one that lost its `.git` file.
        WorktreeState::Missing => (
            vec![Span::new(Role::Error, "missing")],
            Open::Say(format!("The folder or its .git file is gone: {path}")),
        ),
        WorktreeState::Failed(message) => (
            vec![Span::new(Role::Error, message)],
            Open::Say(text::one_line(message)),
        ),
    };
    Row {
        right,
        kind: Kind::of(Item {
            id: RowId::Worktree(worktree.path.clone()),
            open: Some(open),
            copy: Some(worktree.path.to_string_lossy().into_owned()),
            known: Some(Known::by(&[name, &path])),
        }),
        ..Row::text(left)
    }
}

fn worktree_name(branch: Option<&str>) -> &str {
    branch.unwrap_or("detached")
}

/// `standing` is empty while the page is loading. The path comes last, because a narrow terminal
/// cuts the end, and a path is long.
fn worktree_header(name: &str, path: &Path, home: Option<&Path>, standing: Vec<Span>) -> Vec<Span> {
    let mut note = standing;
    if !note.is_empty() {
        note.push(Span::new(Role::Plain, "   "));
    }
    note.push(Span::new(Role::Dim, short_path(path, home)));
    header(format!("WORKTREE  {name}"), note)
}

/// The changes of the worktree, then what the page of its branch shows.
pub fn worktree(detail: &WorktreeDetail, home: Option<&Path>, now: Timestamp) -> Page {
    let WorktreeDetail {
        path,
        branch,
        changes,
        lineage,
    } = detail;
    let standing = standing_note(lineage.standing, lineage.base.as_deref());
    let mut rows = change_rows(changes, path);
    rows.push(Row::blank());
    // Below the changes the history of the base needs a heading, unlike on the base's own page:
    // without one the commits would read as changes, and Tab would not go to them.
    if lineage.standing == Standing::Base {
        rows.push(Row::heading("COMMITS", Some(lineage.commits.len())));
    }
    rows.extend(lineage_rows(lineage, now));
    Page {
        header: worktree_header(worktree_name(branch.as_deref()), path, home, standing),
        rows,
    }
}

fn ready_worktree(
    changes: usize,
    divergence: Option<Divergence>,
    time: Option<Timestamp>,
    now: Timestamp,
) -> Vec<Span> {
    let mut parts = vec![if changes == 0 {
        Span::new(Role::Dim, "clean")
    } else {
        Span::new(Role::Dim, count(changes, "change"))
    }];
    if let Some(Divergence { ahead, behind }) = divergence {
        if ahead > 0 {
            parts.push(Span::new(Role::Added, format!("  ↑{ahead}")));
        }
        if behind > 0 {
            let gap = if ahead > 0 { " " } else { "  " };
            parts.push(Span::new(Role::Dim, format!("{gap}↓{behind}")));
        }
    }
    if let Some(time) = time {
        parts.push(Span::new(
            Role::Dim,
            format!("  {}", text::short_age(time, now)),
        ));
    }
    parts
}

fn short_path(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The folders of a path, with their last slash, and the name in them.
fn split_path(path: &str) -> (&str, &str) {
    // A nested repository ends in a slash, and its name is what stands before it.
    let name_start = path
        .trim_end_matches('/')
        .rfind('/')
        .map_or(0, |slash| slash + 1);
    path.split_at(name_start)
}

fn file_row(file: &ChangedFile, range: DiffRange) -> Row {
    let (role, letter) = match file.kind {
        ChangeKind::Added => (Role::Added, 'A'),
        ChangeKind::Untracked => (Role::Added, '+'),
        ChangeKind::Modified => (Role::Modified, 'M'),
        ChangeKind::TypeChanged => (Role::Modified, 'T'),
        ChangeKind::Deleted => (Role::Removed, 'D'),
        ChangeKind::Unmerged => (Role::Removed, 'U'),
        ChangeKind::Renamed => (Role::Renamed, 'R'),
    };
    let path = file.path.display();
    let (directory, name) = split_path(&path);
    let left = vec![
        Span::new(role, format!("  {letter}")),
        Span::new(Role::Staged, if file.staged { "● " } else { "  " }),
        Span::new(Role::Dim, directory),
        Span::new(Role::Plain, name),
    ];
    let list = FileList::of(&range);
    let open = if file.churn == Churn::NestedRepository {
        Open::Say("No diff: this is a separate repository".into())
    } else {
        let target = DiffTarget {
            path: file.path.clone(),
            old_path: file.old_path.clone(),
            range,
        };
        diff_page(target, churn(&file.churn))
    };
    Row {
        right: churn(&file.churn),
        kind: Kind::of(Item {
            id: RowId::File {
                path: file.path.clone(),
                list,
            },
            open: Some(open),
            copy: Some(path.clone()),
            known: Some(Known::by_path(directory, name)),
        }),
        ..Row::text(left)
    }
}

fn churn(churn: &Churn) -> Vec<Span> {
    match churn {
        Churn::Lines { added, removed } => line_counts(added, removed),
        Churn::Binary => vec![Span::new(Role::Dim, "binary")],
        Churn::Large { bytes } => vec![Span::new(
            Role::Dim,
            format!("{:.1} MB", *bytes as f64 / 1e6),
        )],
        Churn::NestedRepository => vec![Span::new(Role::Dim, "repository")],
        Churn::Unreadable(reason) => vec![Span::new(Role::Error, reason)],
    }
}

fn total_churn(files: &[ChangedFile]) -> Vec<Span> {
    let (mut all_added, mut all_removed) = (0_u64, 0_u64);
    for file in files {
        if let Churn::Lines { added, removed } = file.churn {
            all_added += u64::from(added);
            all_removed += u64::from(removed);
        }
    }
    line_counts(all_added, all_removed)
}

fn line_counts(added: impl Display, removed: impl Display) -> Vec<Span> {
    vec![
        Span::new(Role::Added, format!("+{added}")),
        Span::new(Role::Removed, format!(" −{removed}")),
    ]
}

fn count(number: usize, noun: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {noun}{plural}")
}

static NOT_COLORED: SyntaxSpans = Vec::new();

/// `syntax` holds the colors of each patch line, counted over all hunks. Lines past its end
/// are not colored yet.
pub fn diff(path: &RepoPath, patch: &Patch, syntax: &[SyntaxSpans]) -> Vec<Row> {
    let mut rows: Vec<Row> = patch
        .notes
        .iter()
        .map(|note| message(Role::Dim, note))
        .collect();
    if patch.hunks.is_empty() && rows.is_empty() {
        rows.push(message(Role::Dim, "No differences"));
    }
    let digits = number_width(patch);
    let mut syntax = syntax.iter();
    for hunk in &patch.hunks {
        if !rows.is_empty() {
            rows.push(Row::blank());
        }
        let context = hunk.context.trim();
        rows.push(Row {
            kind: Kind::Hunk,
            ..Row::text(vec![Span::new(
                Role::Hunk,
                format!("  @@ {} {context}", hunk.new_start),
            )])
        });
        let mut added = 0;
        for line in &hunk.lines {
            added = if line.kind == LineKind::Added {
                added + 1
            } else {
                0
            };
            let syntax = syntax.next().unwrap_or(&NOT_COLORED);
            rows.push(line_row(path, line, added, digits, syntax));
        }
    }
    if patch.truncated {
        rows.push(Row::blank());
        rows.push(message(Role::Dim, "This diff is too long to show the rest"));
    }
    rows
}

/// The counts of the patch itself, which may be newer than the row it was opened from. None
/// when the patch does not hold every line, or has something to say instead of lines.
pub fn diff_header(path: &RepoPath, patch: &Patch) -> Option<Vec<Span>> {
    let is_described = patch.hunks.is_empty() && !patch.notes.is_empty();
    if patch.truncated || is_described {
        return None;
    }
    let count = |kind| patch_lines(patch).filter(|line| line.kind == kind).count();
    let counts = line_counts(count(LineKind::Added), count(LineKind::Removed));
    Some(header(path.display(), counts))
}

pub fn patch_lines(patch: &Patch) -> impl Iterator<Item = &PatchLine> {
    patch.hunks.iter().flat_map(|hunk| &hunk.lines)
}

/// The line of a patch that has `before` others above it, with its hunk.
pub fn diff_line(patch: &Patch, before: usize) -> Option<DiffLine> {
    let mut index = before;
    for hunk in &patch.hunks {
        if index < hunk.lines.len() {
            let hunk = hunk.clone();
            return Some(DiffLine { hunk, index });
        }
        index -= hunk.lines.len();
    }
    None
}

fn line_row(
    path: &RepoPath,
    line: &PatchLine,
    added: u32,
    digits: usize,
    syntax: &SyntaxSpans,
) -> Row {
    Row {
        tint: match line.kind {
            LineKind::Added => Some(Tint::Added),
            LineKind::Removed => Some(Tint::Removed),
            LineKind::Context => None,
        },
        kind: Kind::of(Item {
            id: RowId::Line {
                old: line.old,
                added,
            },
            open: None,
            copy: Some(format!("{}:{}", path.display(), line.new)),
            known: None,
        }),
        ..Row::text(line_spans(line, digits, syntax))
    }
}

/// The digits of the largest line number, at least four.
pub fn number_width(patch: &Patch) -> usize {
    let largest = patch_lines(patch).map(|line| line.old.max(line.new)).max();
    largest.map_or(0, |number| number.to_string().len()).max(4)
}

/// The line number, the marker and the code of a diff line.
pub fn line_spans(line: &PatchLine, digits: usize, syntax: &SyntaxSpans) -> Vec<Span> {
    let (number, marker) = match line.kind {
        LineKind::Added => (line.new, Span::new(Role::Added, "+ ")),
        LineKind::Removed => (line.old, Span::new(Role::Removed, "- ")),
        LineKind::Context => (line.new, Span::new(Role::Plain, "  ")),
    };
    let mut spans = vec![
        Span::new(Role::LineNumber, format!("{number:>digits$} ")),
        marker,
    ];

    let mut cuts = vec![0, line.text.len()];
    cuts.extend(
        syntax
            .iter()
            .flat_map(|(range, _)| [range.start, range.end]),
    );
    cuts.extend(
        line.emphasis
            .iter()
            .flat_map(|range| [range.start, range.end]),
    );
    cuts.sort_unstable();
    cuts.dedup();
    let mut syntax = syntax.iter().peekable();
    let mut emphasis = line.emphasis.iter().peekable();
    for cut in cuts.windows(2) {
        let (start, end) = (cut[0], cut[1]);
        while syntax.next_if(|(range, _)| range.end <= start).is_some() {}
        while emphasis.next_if(|range| range.end <= start).is_some() {}
        let role = match syntax.peek() {
            Some((range, syntax)) if range.start <= start => Role::Syntax(*syntax),
            _ => Role::Plain,
        };
        let mut span = Span::new(role, &line.text[start..end]);
        span.changed = emphasis.peek().is_some_and(|range| range.start <= start);
        spans.push(span);
    }
    spans
}
