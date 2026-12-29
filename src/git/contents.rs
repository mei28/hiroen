//! What a search on the first screen looks through beside the overview.

use std::{path::Path, thread};

use super::{GitError, ask, command::Read, history, joined, parse};
use crate::model::Contents;

pub(super) fn read(top_level: &Path) -> Result<Contents, GitError> {
    let (tracked, commits) = thread::scope(|scope| {
        let tracked = scope.spawn(|| ask(top_level, Read::TrackedFiles, parse::paths));
        let commits = history::of_head(top_level);
        (joined(tracked), commits)
    });
    Ok(Contents {
        tracked: tracked?,
        commits: commits?,
    })
}
