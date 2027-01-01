//! What one commit did to one function.

use std::{ops::RangeInclusive, path::Path, thread};

use super::{
    GitError, Repository, ask,
    command::{self, Read},
    diff, file,
    file_version::{FileVersion, content, version_in},
    joined,
    parse::{self, Malformed},
};
use crate::{
    functions,
    model::{LineKind, Patch, PatchLine, RepoPath, Sha},
    patch,
};

pub(super) type Lines = RangeInclusive<u32>;

/// How many newer commits are asked where the function was. Several, because merges do not say it.
const NEARBY: usize = 10;

/// A function where it is known.
#[derive(Clone, Copy)]
pub(super) struct Place<'a> {
    pub(super) tip: &'a Sha,
    pub(super) path: &'a RepoPath,
    pub(super) lines: &'a Lines,
}

/// `commit` is the one with the number `nth` among those that changed the function. `own_lines` are the
/// lines of the function after it, if git follows others with them.
pub(super) fn read(
    repository: &Repository,
    function: Place,
    commit: &Sha,
    nth: usize,
    own_lines: Option<&Lines>,
) -> Result<Patch, GitError> {
    let read = patches_of(function, nth, 1);
    let answer = command::run_at_most(repository.top_level(), read, diff::MAX_BYTES)?;
    let found = understood(read, parse::commits_with_patches(&answer.bytes))?;
    let Some(found) = found.iter().find(|found| found.commit == *commit) else {
        let detail = format!("commit number {nth} is not {}", commit.as_str());
        return understood(read, Err(Malformed(detail)));
    };
    if let [first_parent, _, ..] = &found.parents[..] {
        return of_merge(repository, function, nth, commit, first_parent);
    }
    let patch = diff::parsed(found.patch, answer.cut);
    Ok(match own_lines {
        Some(lines) => of_function(lines.clone(), patch),
        None => own(patch),
    })
}

/// What a patch of `git log -L` says about the function alone.
fn own(patch: Patch) -> Patch {
    // Without a line there is nothing to cut.
    let lines = present_lines(&patch).unwrap_or(0..=0);
    of_function(lines, patch)
}

fn patches_of(function: Place<'_>, skip: usize, count: usize) -> Read<'_> {
    let Place { tip, path, lines } = function;
    Read::LinesPatches {
        tip,
        path,
        lines,
        skip,
        count,
    }
}

pub(super) fn understood<T>(read: Read, answer: Result<T, Malformed>) -> Result<T, GitError> {
    answer.map_err(|Malformed(detail)| GitError::Unexpected {
        command: read.name(),
        detail,
    })
}

/// The lines of the function in a patch that has nothing else of the new side. From 2.54 on git also
/// shows what was removed right above and right below them.
fn present_lines(patch: &Patch) -> Option<Lines> {
    let present = lines(patch).filter(|line| line.kind != LineKind::Removed);
    range(present.map(|line| line.new), patch.truncated)
}

/// The lines that the function had before, in a patch that has nothing else. None if it is new.
fn former_lines(patch: &Patch) -> Option<Lines> {
    let former = lines(patch).filter(|line| line.kind != LineKind::Added);
    range(former.map(|line| line.old), patch.truncated)
}

fn lines(patch: &Patch) -> impl Iterator<Item = &PatchLine> {
    patch.hunks.iter().flat_map(|hunk| &hunk.lines)
}

/// A patch whose end is missing does not say which line is the last.
fn range(numbers: impl Iterator<Item = u32>, end_is_missing: bool) -> Option<Lines> {
    let numbers: Vec<u32> = numbers.collect();
    let (first, last) = (*numbers.first()?, *numbers.last()?);
    Some(first..=if end_is_missing { u32::MAX } else { last })
}

/// Without what git says about the file, in which its versions differ. Since 2.54 it also names the
/// function above in the header of a hunk.
fn of_function(lines: Lines, patch: Patch) -> Patch {
    let mut patch = Patch {
        notes: Vec::new(),
        ..patch::cut(patch, &lines)
    };
    for hunk in &mut patch.hunks {
        hunk.context.clear();
    }
    patch
}

/// git lists a merge that differs from each parent in the function, but it has no patch for it. This
/// is the patch against the first parent, with as much around it as git shows of other commits.
fn of_merge(
    repository: &Repository,
    function: Place,
    nth: usize,
    merge: &Sha,
    first_parent: &Sha,
) -> Result<Patch, GitError> {
    let top_level = repository.top_level();
    let (later, in_merge) = both(
        || {
            let (commit, lines) = nearest_place(top_level, function, nth)?;
            Ok((file_in(top_level, function, &commit)?, lines))
        },
        || file_in(top_level, function, merge),
    );
    let ((later, lines), in_merge) = (later?, in_merge?);
    let (lines, old_path) = both(
        || lines_in_merge(repository, &lines, &later, &in_merge),
        || old_path(top_level, first_parent, merge, &in_merge.path),
    );
    let lines = lines?.ok_or_else(|| GitError::Unexpected {
        command: "log".to_owned(),
        detail: format!("the function is not in {}", merge.as_str()),
    })?;
    let old_path = old_path?;
    let paths: Vec<&RepoPath> = old_path.iter().chain([&in_merge.path]).collect();
    let whole_function = Read::TextPatch {
        commit: merge,
        paths: &paths,
        around: lines.end() - lines.start(),
    };
    let answer = command::run_at_most(top_level, whole_function, diff::MAX_BYTES)?;
    let patch = diff::parsed(&answer.bytes, answer.cut);
    Ok(of_function(lines, patch))
}

/// A commit near the one with the number `nth`, and where the function is in it. From the last commit
/// it can be a long way, on which the function was renamed and written anew. But the next newer one
/// that changed the function says where it was before, and in between nothing happened to it.
fn nearest_place(top_level: &Path, function: Place, nth: usize) -> Result<(Sha, Lines), GitError> {
    let count = nth.min(NEARBY);
    if count > 0 {
        let read = patches_of(function, nth - count, count);
        let answer = command::run_at_most(top_level, read, diff::MAX_BYTES)?;
        // The answer can be cut in the line that names a commit.
        let whole = diff::whole_lines(&answer.bytes);
        let newer = understood(read, parse::commits_with_patches(whole))?;
        // Other merges say nothing.
        let place = newer.iter().rev().find_map(|newer| {
            let own = own(diff::parsed(newer.patch, answer.cut));
            Some((newer.parents.first()?.clone(), former_lines(&own)?))
        });
        if let Some(place) = place {
            return Ok(place);
        }
    }
    Ok((function.tip.clone(), function.lines.clone()))
}

/// Where the lines of a `later` commit were in the merge.
fn lines_in_merge(
    repository: &Repository,
    lines: &Lines,
    later: &FileVersion,
    in_merge: &FileVersion,
) -> Result<Option<Lines>, GitError> {
    let read = |file: &FileVersion| content(repository.top_level(), &file.version);
    let (later, content) = both(|| read(later), || read(in_merge));
    let (later, content) = (later?, content?);
    let Some(place) = functions::follow_lines(lines, &later, &content) else {
        return Ok(None);
    };
    // The end of the function can look as if it had gone to a neighbour. The function that is at its
    // first line knows its own end.
    let known = repository.functions.of(in_merge, || Ok(&content))?;
    let mut known = known.functions.iter().map(|function| &function.lines);
    let whole = known.find(|lines| lines.contains(place.start())).cloned();
    Ok(Some(whole.unwrap_or(place)))
}

/// The file can have got its present name after `commit`.
fn file_in(top_level: &Path, function: Place, commit: &Sha) -> Result<FileVersion, GitError> {
    if let Some(file) = version_in(top_level, commit, &[function.path])? {
        return Ok(file);
    }
    // The two contents alone do not show a rename if the file has grown since.
    let names = file::names_until(top_level, function.tip, function.path)?;
    let names: Vec<_> = names.iter().collect();
    version_in(top_level, commit, &names)?.ok_or_else(|| no_file(commit))
}

pub(super) fn no_file(commit: &Sha) -> GitError {
    GitError::Unexpected {
        command: "ls-tree".to_owned(),
        detail: format!("the file of the function is not in {}", commit.as_str()),
    }
}

/// Where the merge itself renamed the file from, seen from its first parent.
fn old_path(
    top_level: &Path,
    first_parent: &Sha,
    merge: &Sha,
    path: &RepoPath,
) -> Result<Option<RepoPath>, GitError> {
    if version_in(top_level, first_parent, &[path])?.is_some() {
        return Ok(None);
    }
    let files = Read::FilesBetween {
        old: first_parent,
        new: merge,
    };
    let files = ask(top_level, files, parse::diff_entries)?;
    let file = files.into_iter().find(|file| file.path == *path);
    Ok(file.and_then(|file| file.old_path))
}

/// Asks two things at the same time.
pub(super) fn both<A: Send, B>(
    one: impl FnOnce() -> A + Send,
    other: impl FnOnce() -> B,
) -> (A, B) {
    thread::scope(|scope| {
        let one = scope.spawn(one);
        let other = other();
        (joined(one), other)
    })
}
