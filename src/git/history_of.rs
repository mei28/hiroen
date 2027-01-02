//! Which page has the history of what a person looks at, and what that page shows.

use std::path::Path;

use super::{
    GitError, Repository, ask,
    command::Read,
    file,
    file_version::version_in,
    function_diff::both,
    functions::{self, Searched, follow},
    parse,
    present_file::{self, PresentFile},
    refs::Refs,
    revision::Revision,
    seen_line::{self, old_name},
};
use crate::model::{
    Destination, DiffLine, DiffRange, DiffTarget, FileName, Function, Origin, SeenFunction,
};

pub(super) fn find(repository: &Repository, origin: &Origin) -> Result<Destination, GitError> {
    match (&origin.line, &origin.page) {
        (None, Some(_)) => Ok(Destination::Here { without: None }),
        (None, None) => of_file(repository.top_level(), &origin.target),
        (Some(line), page) => of_line(repository, &origin.target, line, page.as_ref()),
    }
}

fn of_file(top_level: &Path, target: &DiffTarget) -> Result<Destination, GitError> {
    let refs = ask(top_level, Read::Refs, parse::refs)?;
    let name = match changed_here(top_level, target) {
        Some(name) => Some(name),
        None => search(top_level, &refs, target)?.map(|file| file.name),
    };
    match name {
        Some(name) => page_of_file(top_level, &refs, name, None),
        None => Ok(Destination::Nowhere),
    }
}

fn of_line(
    repository: &Repository,
    target: &DiffTarget,
    line: &DiffLine,
    page: Option<&FileName>,
) -> Result<Destination, GitError> {
    let top_level = repository.top_level();
    // To find the functions takes longest, and to find the file again can take several questions. So neither
    // version waits for the other one. If both are the same, it is still searched only once.
    let (present, seen) = both(
        || {
            let refs = ask(top_level, Read::Refs, parse::refs)?;
            let name = page.cloned().or_else(|| changed_here(top_level, target));
            let file = match name {
                Some(name) => Some(with_version(top_level, &refs, name)?),
                None => search(top_level, &refs, target)?,
            };
            let version = file.as_ref().and_then(|file| file.version.as_ref());
            let searched = version.map(|version| Searched::read(repository, version));
            Ok((refs, file, searched.transpose()?))
        },
        || seen_line::function_at(repository, target, line),
    );
    let ((refs, file, present), seen) = (present?, seen?);
    let Some(file) = file else {
        return Ok(Destination::Nowhere);
    };
    let same = seen.as_ref().zip(present.as_ref());
    if let Some(function) = same.and_then(|(seen, now)| follow(&seen.function, &seen.file, now)) {
        return page_of_function(repository, &refs, file, function);
    }
    let without = seen.map(|seen| seen.function.name);
    match page {
        Some(_) => Ok(Destination::Here { without }),
        None => page_of_file(top_level, &refs, file.name, without),
    }
}

fn page_of_file(
    top_level: &Path,
    refs: &Refs,
    file: FileName,
    without: Option<String>,
) -> Result<Destination, GitError> {
    Ok(Destination::File {
        commits: file::history_by(top_level, refs, &file.path, &file.committed_as)?,
        file,
        without,
    })
}

fn page_of_function(
    repository: &Repository,
    refs: &Refs,
    file: PresentFile,
    function: Function,
) -> Result<Destination, GitError> {
    let (Some(head), Some(version)) = (refs.head(), file.version) else {
        unreachable!("the function is in the last commit");
    };
    Ok(Destination::Function {
        file: file.name,
        seen: SeenFunction {
            version: version.version.clone(),
            function: function.clone(),
        },
        detail: functions::detail(repository, refs, &head.target, version, function)?,
    })
}

/// The file if it is one of the changes that are not committed here. Their list has both names.
fn changed_here(top_level: &Path, target: &DiffTarget) -> Option<FileName> {
    match &target.range {
        DiffRange::Uncommitted { work_tree } | DiffRange::Untracked { work_tree } => {
            (work_tree == top_level).then(|| FileName {
                path: target.path.clone(),
                committed_as: old_name(target).clone(),
            })
        }
        DiffRange::Commit(_) | DiffRange::Between { .. } | DiffRange::Function { .. } => None,
    }
}

fn with_version(top_level: &Path, refs: &Refs, name: FileName) -> Result<PresentFile, GitError> {
    let names = [&name.path, &name.committed_as];
    let version = match refs.head() {
        Some(head) => version_in(top_level, &head.target, &names)?,
        None => None,
    };
    Ok(PresentFile { name, version })
}

/// The file by the name it has in a commit that the last one may not know.
fn search(
    top_level: &Path,
    refs: &Refs,
    target: &DiffTarget,
) -> Result<Option<PresentFile>, GitError> {
    let Some(head) = refs.head() else {
        return Ok(None);
    };
    let (name, seen_in) = match &target.range {
        DiffRange::Uncommitted { work_tree } | DiffRange::Untracked { work_tree } => {
            (old_name(target), Revision::LastOf(work_tree))
        }
        DiffRange::Commit(commit)
        | DiffRange::Between { new: commit, .. }
        | DiffRange::Function { tip: commit, .. } => (&target.path, Revision::Commit(commit)),
    };
    present_file::search(top_level, &head.target, name, seen_in)
}
