//! Files git does not know. git says only their names, so hiroen reads them itself.

use std::{fs, io, os::unix::ffi::OsStrExt, path::Path};

use crate::{
    model::{ChangeKind, ChangedFile, Churn, RepoPath},
    patch,
};

/// A larger file is not read on every refresh.
const MAX_COUNTED_BYTES: u64 = 1 << 20;

/// None when the file is gone since git listed it.
pub(super) fn change(top_level: &Path, path: &RepoPath) -> Option<ChangedFile> {
    let churn = if is_repository(path) {
        Churn::NestedRepository
    } else {
        match churn(&top_level.join(path.as_os_str())) {
            Ok(churn) => churn,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => Churn::Unreadable(error.to_string()),
        }
    };
    Some(ChangedFile {
        path: path.clone(),
        old_path: None,
        kind: ChangeKind::Untracked,
        staged: false,
        churn,
    })
}

/// git names a directory only when it does not look inside, which is when it holds another
/// repository.
fn is_repository(path: &RepoPath) -> bool {
    path.as_os_str().as_bytes().ends_with(b"/")
}

fn churn(path: &Path) -> io::Result<Churn> {
    let metadata = fs::symlink_metadata(path)?;
    let content = if metadata.is_symlink() {
        fs::read_link(path)?.into_os_string().into_encoded_bytes()
    } else if metadata.len() > MAX_COUNTED_BYTES {
        return Ok(Churn::Large {
            bytes: metadata.len(),
        });
    } else {
        fs::read(path)?
    };
    Ok(if patch::is_binary(&content) {
        Churn::Binary
    } else {
        Churn::Lines {
            added: count_lines(&content),
            removed: 0,
        }
    })
}

fn count_lines(content: &[u8]) -> u32 {
    let ends = content.iter().filter(|&&byte| byte == b'\n').count();
    let unfinished = content.last().is_some_and(|&last| last != b'\n');
    // Never cut: the content is at most MAX_COUNTED_BYTES long.
    (ends + usize::from(unfinished)) as u32
}
