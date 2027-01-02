//! Where `H` leads from the selected row. No I/O.

use std::path::Path;

use crate::{
    model::{
        Answer, ChangedFile, Destination, DiffLine, DiffRange, DiffTarget, FileName, Origin, Query,
        RepoPath,
    },
    rows::{self, FileList, Item, Open, RowId},
};

/// What `H` does.
pub enum Way {
    /// The page is known, or there is none and the reason is known.
    Open(Open),
    /// Only git can say which page it is.
    Ask(Box<Origin>),
}

/// What a person looks at when they press `H`.
pub struct Place<'a> {
    pub page: &'a Query,
    /// The page that this one was opened from, unless that is the first screen.
    pub below: Option<&'a Query>,
    /// The selected one.
    pub row: Option<&'a Item>,
    /// The line that the row is, on a diff.
    pub line: Option<DiffLine>,
    /// The one hiroen was opened in.
    pub work_tree: Option<&'a Path>,
}

impl Place<'_> {
    /// None if no row is selected on a page that is not about one file.
    pub fn way(self) -> Option<Way> {
        Some(match self.page {
            Query::Function {
                path, committed_as, ..
            } => file_page(path, committed_as),
            Query::File { .. } | Query::FileCommits { .. } => on_the_page_of_a_file(self.row),
            Query::Diff(target) => of_a_diff(target, self.line, self.below),
            _ => of_a_row(self.row?, self.work_tree),
        })
    }
}

/// A function has a history of its own. The page itself is that of every other row.
fn on_the_page_of_a_file(row: Option<&Item>) -> Way {
    match row {
        Some(Item {
            id: RowId::Function { .. },
            open: Some(open),
            ..
        }) => Way::Open(open.clone()),
        _ => here_already(),
    }
}

fn of_a_diff(target: &DiffTarget, line: Option<DiffLine>, below: Option<&Query>) -> Way {
    let page = match below {
        // The page below is the history of the function. What is left is that of its file.
        Some(Query::Function {
            path, committed_as, ..
        }) => return file_page(path, committed_as),
        Some(Query::File { path, committed_as } | Query::FileCommits { path, committed_as }) => {
            Some(file_name(path, committed_as))
        }
        _ => None,
    };
    if page.is_some() && line.is_none() {
        return here_already();
    }
    ask(target, line, page)
}

fn of_a_row(row: &Item, work_tree: Option<&Path>) -> Way {
    let RowId::File { path, list } = &row.id else {
        return say("No history here: this row names no file");
    };
    match &row.open {
        Some(open) if *list == FileList::Everything => Way::Open(open.clone()),
        Some(Open::Page {
            query: Query::Diff(target),
            ..
        }) => of_a_change(target, work_tree),
        // Only a repository inside this one has no diff. It has no history here either.
        _ => file_page(path, path),
    }
}

/// The changes of the own work tree come with the name that the last commit has for the file. In any other
/// list the file can be one that HEAD has under another name or never had.
fn of_a_change(target: &DiffTarget, own_work_tree: Option<&Path>) -> Way {
    match &target.range {
        DiffRange::Uncommitted { work_tree } | DiffRange::Untracked { work_tree }
            if Some(work_tree.as_path()) == own_work_tree =>
        {
            let committed_as = target.old_path.as_ref().unwrap_or(&target.path);
            file_page(&target.path, committed_as)
        }
        _ => ask(target, None, None),
    }
}

fn ask(target: &DiffTarget, line: Option<DiffLine>, page: Option<FileName>) -> Way {
    Way::Ask(Box::new(Origin {
        target: target.clone(),
        line,
        page,
    }))
}

fn file_page(path: &RepoPath, committed_as: &RepoPath) -> Way {
    Way::Open(rows::file_page(file_name(path, committed_as)))
}

fn file_name(path: &RepoPath, committed_as: &RepoPath) -> FileName {
    FileName {
        path: path.clone(),
        committed_as: committed_as.clone(),
    }
}

fn here_already() -> Way {
    say("This is the history of this file already")
}

fn say(text: &str) -> Way {
    Way::Open(Open::Say(text.to_owned()))
}

/// What comes of an answer to [`Way::Ask`].
pub struct Arrival {
    /// The page that opens, with the answer to its own question.
    pub page: Option<(Open, Answer)>,
    /// What a person has to know about it, or why no page opens.
    pub message: Option<String>,
}

impl Arrival {
    /// `changes` are those of the work tree that hiroen was opened in.
    pub fn at(destination: Destination, changes: &[ChangedFile]) -> Self {
        let no_function = |name| format!("This function is not in the last commit: {name}");
        match destination {
            Destination::Function { file, seen, detail } => {
                let page = rows::function_page(named_now(file, changes), seen);
                Self {
                    page: Some((page, Answer::Function(detail))),
                    message: None,
                }
            }
            Destination::File {
                file,
                commits,
                without,
            } => {
                let page = rows::file_page(named_now(file, changes));
                Self {
                    page: Some((page, Answer::File(commits))),
                    message: without.map(no_function),
                }
            }
            Destination::Here { without } => Self {
                page: None,
                message: Some(without.map_or_else(
                    || "No function on this line, and you came from the history of its file".into(),
                    no_function,
                )),
            },
            Destination::Nowhere => Self {
                page: None,
                message: Some("No history here: HEAD never had this file".into()),
            },
        }
    }
}

/// git looks for a file in commits. If it is renamed and that is not committed, only the list of changes
/// has the new name.
fn named_now(file: FileName, changes: &[ChangedFile]) -> FileName {
    match rows::renamed_from(&file.path, changes) {
        Some(change) if file.path == file.committed_as => FileName {
            path: change.path.clone(),
            ..file
        },
        _ => file,
    }
}
