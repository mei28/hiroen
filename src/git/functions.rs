//! The functions of a file as the last commit has them, and the commits that changed one of them.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};

use super::{
    GitError, Repository, ask,
    command::Read,
    file_version::{FileVersion, content, version_in},
    function_diff::both,
    function_log, lock, parse,
    refs::Refs,
};
use crate::{
    functions::{self, Outline},
    model::{Function, FunctionDetail, RepoPath, SeenFunction, Sha},
};

/// Empty until one thread has searched the file. The others wait for it.
type Search = Arc<OnceLock<Arc<Outline>>>;

/// The functions of each version of a file that was read. The same content under the same name
/// never has other ones, so what is known stays true.
#[derive(Default)]
pub(super) struct KnownFunctions(Mutex<HashMap<FileVersion, Search>>);

impl KnownFunctions {
    /// Searches a version once, although two threads ask for it at the same time.
    pub(super) fn of<C: AsRef<[u8]>>(
        &self,
        file: &FileVersion,
        content: impl FnOnce() -> Result<C, GitError>,
    ) -> Result<Arc<Outline>, GitError> {
        let known = Arc::clone(lock(&self.0).entry(file.clone()).or_default());
        if let Some(outline) = known.get() {
            return Ok(Arc::clone(outline));
        }
        let content = content()?;
        let outline = known.get_or_init(|| Outline::of(&file.path, content.as_ref()).into());
        Ok(Arc::clone(outline))
    }
}

/// Empty when the last commit has no such file, and before the first commit.
pub(super) fn of_file(
    repository: &Repository,
    path: &RepoPath,
    committed_as: &RepoPath,
) -> Result<Vec<SeenFunction>, GitError> {
    let top_level = repository.top_level();
    let refs = ask(top_level, Read::Head, parse::refs)?;
    let Some(head) = refs.head() else {
        return Ok(Vec::new());
    };
    let Some(file) = version_in(top_level, &head.target, &[path, committed_as])? else {
        return Ok(Vec::new());
    };
    let outline = repository
        .functions
        .of(&file, || content(top_level, &file.version))?;
    Ok(outline
        .functions
        .iter()
        .map(|function| SeenFunction {
            version: file.version.clone(),
            function: function.clone(),
        })
        .collect())
}

/// Fails when the last commit has no such function any more.
pub(super) fn history(
    repository: &Repository,
    path: &RepoPath,
    committed_as: &RepoPath,
    seen: &SeenFunction,
) -> Result<FunctionDetail, GitError> {
    let gone = || GitError::NoSuchFunction {
        name: seen.function.name.clone(),
        path: path.clone(),
    };
    let top_level = repository.top_level();
    let refs = ask(top_level, Read::Refs, parse::refs)?;
    let tip = &refs.head().ok_or_else(gone)?.target;
    let file = version_in(top_level, tip, &[path, committed_as])?.ok_or_else(gone)?;
    let function = if file.version == seen.version {
        seen.function.clone()
    } else {
        // The page was opened while the file still had this name in the last commit.
        let old = FileVersion {
            path: committed_as.clone(),
            version: seen.version.clone(),
        };
        let (old, new) = both(
            || Searched::read(repository, &old),
            || Searched::read(repository, &file),
        );
        follow(&seen.function, &old?, &new?).ok_or_else(gone)?
    };
    detail(repository, &refs, tip, file, function)
}

/// `function` is that of `file` in the commit `tip`.
pub(super) fn detail(
    repository: &Repository,
    refs: &Refs,
    tip: &Sha,
    file: FileVersion,
    function: Function,
) -> Result<FunctionDetail, GitError> {
    Ok(FunctionDetail {
        commits: function_log::read(repository, refs, tip, &file, &function)?,
        tip: tip.clone(),
        path: file.path,
        function,
    })
}

/// A version of a file that was read, with its functions.
pub(super) struct Searched {
    pub(super) content: Vec<u8>,
    pub(super) outline: Arc<Outline>,
}

impl Searched {
    pub(super) fn read(repository: &Repository, file: &FileVersion) -> Result<Self, GitError> {
        let content = content(repository.top_level(), &file.version)?;
        let outline = repository.functions.of(file, || Ok(&content))?;
        Ok(Self { content, outline })
    }

    fn version(&self) -> functions::Version<'_> {
        functions::Version {
            content: &self.content,
            functions: &self.outline.functions,
        }
    }
}

/// What a function of the `old` version is in the `new` one. None when it is gone.
pub(super) fn follow(function: &Function, old: &Searched, new: &Searched) -> Option<Function> {
    functions::follow(function, old.version(), new.version()).cloned()
}

#[cfg(test)]
mod tests {
    use std::{sync::Barrier, thread};

    use super::*;
    use crate::model::Sha;

    /// A person goes back and opens the page again while a long file is still searched.
    #[test]
    fn searches_a_version_once_although_two_threads_want_it() {
        let known = KnownFunctions::default();
        let file = FileVersion {
            path: RepoPath::new("garden.rs"),
            version: Sha::new("1"),
        };
        let neither_knows_it = Barrier::new(2);
        let search = || {
            let content = || {
                neither_knows_it.wait();
                Ok(b"fn sweep() {}\n".to_vec())
            };
            known.of(&file, content).unwrap()
        };

        let (one, other) = thread::scope(|scope| {
            let one = scope.spawn(search);
            let other = search();
            (one.join().unwrap(), other)
        });

        assert_eq!(one.functions.len(), 1);
        assert!(Arc::ptr_eq(&one, &other), "each thread has its own result");
    }
}
