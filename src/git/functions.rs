//! The functions of a file as the last commit has them.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};

use super::{
    GitError, Repository, ask,
    command::Read,
    file_version::{FileVersion, content, version_in},
    lock, parse,
};
use crate::{
    functions,
    model::{Function, RepoPath, SeenFunction},
};

/// Empty until one thread has searched the file. The others wait for it.
type Search = Arc<OnceLock<Arc<[Function]>>>;

/// The functions of each version of a file that was read. The same content under the same name
/// never has other ones, so what is known stays true.
#[derive(Default)]
pub(super) struct KnownFunctions(Mutex<HashMap<FileVersion, Search>>);

impl KnownFunctions {
    /// Searches a version once, although two threads ask for it at the same time.
    fn of(
        &self,
        file: &FileVersion,
        content: impl FnOnce() -> Result<Vec<u8>, GitError>,
    ) -> Result<Arc<[Function]>, GitError> {
        let known = Arc::clone(lock(&self.0).entry(file.clone()).or_default());
        if let Some(functions) = known.get() {
            return Ok(Arc::clone(functions));
        }
        let content = content()?;
        let functions = known.get_or_init(|| functions::find(&file.path, &content).into());
        Ok(Arc::clone(functions))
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
    let functions = repository
        .functions
        .of(&file, || content(top_level, &file.version))?;
    Ok(functions
        .iter()
        .map(|function| SeenFunction {
            version: file.version.clone(),
            function: function.clone(),
        })
        .collect())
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

        assert_eq!(one.len(), 1);
        assert!(Arc::ptr_eq(&one, &other), "each thread has its own result");
    }
}
