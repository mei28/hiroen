//! The patch of one file.

use std::{path::Path, thread};

use super::{
    GitError, Repository, ask,
    command::{self, Read, Since},
    function_diff::{self, Place},
    joined, parse, untracked,
};
use crate::{
    model::{DiffRange, DiffTarget, Patch, RepoPath},
    patch,
};

/// The end of a longer patch is cut. Nobody reads that far, and it would have to be kept in
/// memory.
pub(super) const MAX_BYTES: u64 = 8 << 20;

/// Commits are the same in every work tree, so they are read in that of the repository.
pub(super) fn read(repository: &Repository, target: &DiffTarget) -> Result<Patch, GitError> {
    let top_level = repository.top_level();
    // git finds a rename only when it sees both paths.
    let paths: Vec<&RepoPath> = target.old_path.iter().chain([&target.path]).collect();
    let paths = paths.as_slice();
    match &target.range {
        DiffRange::Uncommitted { work_tree } => since_last_commit(work_tree, paths),
        DiffRange::Untracked { work_tree } => untracked::patch(work_tree, &target.path),
        DiffRange::Commit(commit) => patch(top_level, Read::CommitPatch { commit, paths }),
        DiffRange::Function {
            tip,
            lines,
            commit,
            nth,
            own_lines,
        } => {
            let path = &target.path;
            let function = Place { tip, path, lines };
            function_diff::read(repository, function, commit, *nth, own_lines.as_ref())
        }
        DiffRange::Between { old, new } => patch(top_level, Read::PatchBetween { old, new, paths }),
    }
}

fn since_last_commit(top_level: &Path, paths: &[&RepoPath]) -> Result<Patch, GitError> {
    let since = |since| patch(top_level, Read::WorkTreePatch { since, paths });
    let (head, patch) = thread::scope(|scope| {
        let head = scope.spawn(|| ask(top_level, Read::Head, parse::refs));
        let patch = since(Since::LastCommit);
        (joined(head), patch)
    });
    if head?.head().is_some() {
        return patch;
    }
    // The other answer is only that HEAD does not resolve.
    let empty_tree = ask(top_level, Read::EmptyTree, parse::object_name)?;
    since(Since::EmptyTree(&empty_tree))
}

fn patch(top_level: &Path, read: Read) -> Result<Patch, GitError> {
    let answer = command::run_at_most(top_level, read, MAX_BYTES)?;
    Ok(parsed(&answer.bytes, answer.cut))
}

/// `cut` says that git had more to print.
pub(super) fn parsed(diff: &[u8], cut: bool) -> Patch {
    if cut {
        Patch {
            truncated: true,
            ..patch::parse(whole_lines(diff))
        }
    } else {
        patch::parse(diff)
    }
}

/// `content` up to its last newline.
pub(super) fn whole_lines(content: &[u8]) -> &[u8] {
    let end = content.iter().rposition(|&byte| byte == b'\n');
    &content[..end.map_or(0, |end| end + 1)]
}
