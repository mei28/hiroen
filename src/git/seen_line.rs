//! Which function has a line of a diff.

use std::path::Path;

use super::{
    GitError, Repository,
    file_version::{on_disk, version_in},
    functions::Searched,
    revision::Revision,
};
use crate::{
    functions::Outline,
    model::{DiffLine, DiffRange, DiffTarget, Function, LineKind, PatchLine, RepoPath},
    patch,
};

/// A function in the version of the file that a diff shows.
pub(super) struct Seen {
    pub(super) file: Searched,
    pub(super) function: Function,
}

/// None if the line is in no function, or is not where the diff has it any more.
pub(super) fn function_at(
    repository: &Repository,
    target: &DiffTarget,
    line: &DiffLine,
) -> Result<Option<Seen>, GitError> {
    for place in places(target, line) {
        let Some(file) = place.read(repository)? else {
            continue;
        };
        if place.is_in(&file) {
            let mut functions = file.outline.functions.iter();
            let function = functions.find(|function| function.lines.contains(&place.line));
            let function = function.cloned();
            return Ok(function.map(|function| Seen { file, function }));
        }
    }
    Ok(None)
}

/// Where a line of a diff can be found.
struct Place<'a> {
    side: Side<'a>,
    path: &'a RepoPath,
    line: u32,
    /// What the hunk of the line has on this side, each with its number.
    hunk: Vec<(u32, &'a str)>,
}

/// What a diff compares.
enum Side<'a> {
    Commit(Revision<'a>),
    /// The files of a work tree.
    Disk(&'a Path),
}

/// The first one that has the line counts.
///
/// An added or an unchanged line has its number in the new version, and a removed one in the old version:
/// only there it is in a function. An unchanged line that is not committed has its old number. Mostly the old
/// version is the last commit here, and then no function has to be followed. After a commit of just this
/// change, the line is still on disk.
fn places<'a>(target: &'a DiffTarget, line: &'a DiffLine) -> Vec<Place<'a>> {
    let DiffLine { hunk, index } = line;
    let line = &hunk.lines[*index];
    let without = |kind, number: fn(&PatchLine) -> u32| {
        let lines = hunk.lines.iter().filter(|line| line.kind != kind);
        lines
            .map(|line| (number(line), line.text.as_str()))
            .collect()
    };
    let before = |revision| Place {
        side: Side::Commit(revision),
        path: old_name(target),
        line: line.old,
        hunk: without(LineKind::Added, |line| line.old),
    };
    let after = |side| Place {
        side,
        path: &target.path,
        line: line.new,
        hunk: without(LineKind::Removed, |line| line.new),
    };
    let after_commit = |commit| after(Side::Commit(Revision::Commit(commit)));
    match (&target.range, line.kind) {
        (DiffRange::Commit(commit), LineKind::Removed) => {
            vec![before(Revision::FirstParentOf(commit))]
        }
        (DiffRange::Between { old, .. }, LineKind::Removed) => vec![before(Revision::Commit(old))],
        (
            DiffRange::Commit(new) | DiffRange::Between { new, .. },
            LineKind::Added | LineKind::Context,
        ) => vec![after_commit(new)],
        (DiffRange::Uncommitted { work_tree }, LineKind::Removed) => {
            vec![before(Revision::LastOf(work_tree))]
        }
        (DiffRange::Uncommitted { work_tree }, LineKind::Context) => vec![
            before(Revision::LastOf(work_tree)),
            after(Side::Disk(work_tree)),
        ],
        (DiffRange::Uncommitted { work_tree }, LineKind::Added)
        | (DiffRange::Untracked { work_tree }, _) => vec![after(Side::Disk(work_tree))],
        // All of its lines are about the function.
        (DiffRange::Function { tip, lines, .. }, _) => vec![Place {
            line: *lines.start(),
            ..after_commit(tip)
        }],
    }
}

/// What the file is called on the old side of the diff.
pub(super) fn old_name(target: &DiffTarget) -> &RepoPath {
    target.old_path.as_ref().unwrap_or(&target.path)
}

impl Place<'_> {
    /// None if there is no file that can have functions.
    fn read(&self, repository: &Repository) -> Result<Option<Searched>, GitError> {
        let top_level = repository.top_level();
        match &self.side {
            Side::Disk(work_tree) => {
                let content = on_disk(work_tree, self.path)?;
                Ok(content.map(|content| Searched {
                    outline: Outline::of(self.path, &content).into(),
                    content,
                }))
            }
            Side::Commit(revision) => {
                let Some(commit) = revision.commit(top_level)? else {
                    return Ok(None);
                };
                let file = version_in(top_level, &commit, &[self.path])?;
                file.map(|file| Searched::read(repository, &file))
                    .transpose()
            }
        }
    }

    /// Whether the file still has the line here. A work tree can have another last commit or another file
    /// since the diff was read, and a filter of git can have moved the lines. The line alone says little:
    /// many read the same.
    fn is_in(&self, file: &Searched) -> bool {
        if let Side::Commit(Revision::Commit(_) | Revision::FirstParentOf(_)) = self.side {
            return true;
        }
        // As a patch, the lines have lost the same endings as those of the hunk.
        let whole = patch::of_new_file(&file.content, "100644");
        let lines: Vec<_> = whole.hunks.iter().flat_map(|hunk| &hunk.lines).collect();
        let has = |&(number, text): &(u32, &str)| {
            let line = lines.get(number as usize - 1);
            line.is_some_and(|line| line.text == text)
        };
        self.hunk.iter().all(has)
    }
}
