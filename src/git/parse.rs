//! Parsers for what git prints. Lists come with NUL after each field, because every other byte
//! can be part of a path or a subject.

use std::{
    collections::HashMap, ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf, str::FromStr,
};

use super::refs::{Ref, Refs};
use crate::model::{ChangeKind, ChangedFile, Churn, Commit, Divergence, RepoPath, Sha, Timestamp};

/// git printed something hiroen does not know, with what it was.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Malformed(pub(super) String);

/// `git version 2.50.1 (Apple Git-155)` to `(2, 50, 1)`. A build between two releases, such as
/// `2.45.GIT`, has no third number and counts as the older one.
pub(super) fn version(output: &[u8]) -> Result<(u32, u32, u32), Malformed> {
    let text = String::from_utf8_lossy(output);
    let number = text.trim().strip_prefix("git version ");
    number
        .and_then(|number| {
            let mut parts = number.split(['.', '-', ' ']).map(|part| part.parse().ok());
            Some((
                parts.next()??,
                parts.next()??,
                parts.next().flatten().unwrap_or(0),
            ))
        })
        .ok_or_else(|| Malformed(text.trim().to_owned()))
}

/// The NUL-terminated fields of an answer.
struct Fields<'a> {
    rest: &'a [u8],
}

impl<'a> Fields<'a> {
    fn new(output: &'a [u8]) -> Self {
        Self { rest: output }
    }

    fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    fn next(&mut self) -> Result<&'a [u8], Malformed> {
        let end = self
            .rest
            .iter()
            .position(|&byte| byte == 0)
            .ok_or_else(|| malformed(self.rest))?;
        let field = &self.rest[..end];
        self.rest = &self.rest[end + 1..];
        Ok(field)
    }

    fn path(&mut self) -> Result<RepoPath, Malformed> {
        self.next().map(path)
    }

    fn text(&mut self) -> Result<String, Malformed> {
        self.next().map(text)
    }

    fn sha(&mut self) -> Result<Sha, Malformed> {
        self.text().map(Sha::new)
    }
}

fn malformed(bytes: &[u8]) -> Malformed {
    const SHOWN: usize = 200;
    Malformed(String::from_utf8_lossy(&bytes[..bytes.len().min(SHOWN)]).into_owned())
}

fn path(bytes: &[u8]) -> RepoPath {
    RepoPath::new(OsString::from_vec(bytes.to_vec()))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn number<T: FromStr>(bytes: &[u8]) -> Result<T, Malformed> {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|digits| digits.parse().ok())
        .ok_or_else(|| malformed(bytes))
}

/// Splits `line` at its first `N - 1` spaces.
fn columns<const N: usize>(line: &[u8]) -> Result<[&[u8]; N], Malformed> {
    line.splitn(N, |&byte| byte == b' ')
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| malformed(line))
}

/// The one name `git hash-object` prints.
pub(super) fn object_name(output: &[u8]) -> Result<Sha, Malformed> {
    let names = object_names(output)?;
    names.into_iter().next().ok_or_else(|| malformed(output))
}

/// The names `git hash-object` prints, one on each line.
pub(super) fn object_names(output: &[u8]) -> Result<Vec<Sha>, Malformed> {
    Ok(text(output).lines().map(Sha::new).collect())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Status {
    /// The commit of HEAD. None before the first one.
    pub(super) head: Option<Sha>,
    /// None when HEAD is detached.
    pub(super) branch: Option<String>,
    pub(super) upstream: Option<Divergence>,
    /// The number of entries. A rename is one.
    pub(super) changes: usize,
    /// By path. A rename is here under both names.
    pub(super) tracked: HashMap<RepoPath, Tracked>,
    pub(super) untracked: Vec<RepoPath>,
}

/// Where a tracked file differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tracked {
    /// Between the last commit and the index, and between the index and the disk.
    Changed {
        index: bool,
        disk: bool,
    },
    Unmerged,
}

/// `git status --porcelain=v2 -z --branch`
pub(super) fn status(output: &[u8]) -> Result<Status, Malformed> {
    let mut status = Status {
        head: None,
        branch: None,
        upstream: None,
        changes: 0,
        tracked: HashMap::new(),
        untracked: Vec::new(),
    };
    let mut fields = Fields::new(output);
    while !fields.is_empty() {
        let line = fields.next()?;
        let (kind, rest) = line.split_at_checked(2).ok_or_else(|| malformed(line))?;
        if kind == b"# " {
            status_header(&mut status, rest)?;
            continue;
        }
        status.changes += 1;
        match kind {
            b"1 " => {
                let [states, _, _, _, _, _, _, name] = columns(rest)?;
                status.tracked.insert(path(name), changed(states)?);
            }
            b"2 " => {
                let [states, _, _, _, _, _, _, _, name] = columns(rest)?;
                status.tracked.insert(path(name), changed(states)?);
                // git diff can see a deletion and a new file where git status sees a rename.
                status.tracked.insert(fields.path()?, changed(states)?);
            }
            b"u " => {
                let [_, _, _, _, _, _, _, _, _, name] = columns(rest)?;
                status.tracked.insert(path(name), Tracked::Unmerged);
            }
            b"? " => status.untracked.push(path(rest)),
            _ => return Err(malformed(line)),
        }
    }
    Ok(status)
}

fn status_header(status: &mut Status, header: &[u8]) -> Result<(), Malformed> {
    let Some((name, value)) = text(header)
        .split_once(' ')
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
    else {
        return Err(malformed(header));
    };
    match name.as_str() {
        "branch.oid" => status.head = (value != "(initial)").then(|| Sha::new(value)),
        "branch.head" => status.branch = (value != "(detached)").then_some(value),
        "branch.ab" => {
            let (ahead, behind) = value
                .strip_prefix('+')
                .and_then(|value| value.split_once(" -"))
                .ok_or_else(|| malformed(header))?;
            status.upstream = Some(Divergence {
                ahead: number(ahead.as_bytes())?,
                behind: number(behind.as_bytes())?,
            });
        }
        // git asks its readers to skip headers they do not know.
        _ => {}
    }
    Ok(())
}

fn changed(states: &[u8]) -> Result<Tracked, Malformed> {
    match states {
        [index, disk] => Ok(Tracked::Changed {
            index: *index != b'.',
            disk: *disk != b'.',
        }),
        _ => Err(malformed(states)),
    }
}

/// One file of `git diff --raw --numstat --no-abbrev -z`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct DiffEntry {
    pub(super) path: RepoPath,
    pub(super) old_path: Option<RepoPath>,
    pub(super) kind: ChangeKind,
    /// None when git found no difference in the lines.
    pub(super) churn: Option<Churn>,
    /// The old object, when the file is listed only because its times on disk are not those in
    /// the index. Its content can still be the same.
    pub(super) unverified: Option<Sha>,
}

impl DiffEntry {
    pub(super) fn into_change(self) -> ChangedFile {
        ChangedFile {
            path: self.path,
            old_path: self.old_path,
            kind: self.kind,
            staged: false,
            churn: self.churn.unwrap_or(Churn::Lines {
                added: 0,
                removed: 0,
            }),
        }
    }
}

pub(super) fn diff_entries(output: &[u8]) -> Result<Vec<DiffEntry>, Malformed> {
    let mut fields = Fields::new(output);
    let mut entries = Vec::new();
    while fields.rest.starts_with(b":") {
        entries.push(raw_entry(&mut fields)?);
    }
    let mut churns = HashMap::new();
    while !fields.is_empty() {
        let (path, churn) = numstat_entry(&mut fields)?;
        churns.insert(path, churn);
    }
    for entry in &mut entries {
        entry.churn = churns.remove(&entry.path);
    }
    Ok(entries)
}

/// `:<old mode> <new mode> <old object> <new object> <status>`, then one path or two.
fn raw_entry(fields: &mut Fields) -> Result<DiffEntry, Malformed> {
    let line = fields.next()?;
    let [old_mode, new_mode, old, new, status] = columns(&line[1..])?;
    let kind = match status.first() {
        Some(b'A') => ChangeKind::Added,
        Some(b'D') => ChangeKind::Deleted,
        Some(b'M') => ChangeKind::Modified,
        Some(b'R') => ChangeKind::Renamed,
        Some(b'T') => ChangeKind::TypeChanged,
        Some(b'U') => ChangeKind::Unmerged,
        _ => return Err(malformed(line)),
    };
    let old_path = match kind {
        ChangeKind::Renamed => Some(fields.path()?),
        _ => None,
    };
    let content_is_known = new.iter().any(|&digit| digit != b'0');
    let unverified = kind == ChangeKind::Modified && old_mode == new_mode && !content_is_known;
    Ok(DiffEntry {
        path: fields.path()?,
        old_path,
        kind,
        churn: None,
        unverified: unverified.then(|| Sha::new(text(old))),
    })
}

/// `<added> TAB <removed> TAB <path>`. A rename has no path there, but two after it.
fn numstat_entry(fields: &mut Fields) -> Result<(RepoPath, Churn), Malformed> {
    let line = fields.next()?;
    let mut columns = line.splitn(3, |&byte| byte == b'\t');
    let (Some(added), Some(removed), Some(name)) = (columns.next(), columns.next(), columns.next())
    else {
        return Err(malformed(line));
    };
    let churn = if added == b"-" {
        Churn::Binary
    } else {
        Churn::Lines {
            added: number(added)?,
            removed: number(removed)?,
        }
    };
    if !name.is_empty() {
        return Ok((path(name), churn));
    }
    fields.next()?;
    Ok((fields.path()?, churn))
}

/// `for-each-ref`, whose records end in a newline after their last NUL.
pub(super) fn refs(output: &[u8]) -> Result<Refs, Malformed> {
    let mut refs = Vec::new();
    for mut fields in records(output) {
        let name = fields.text()?;
        let object = fields.sha()?;
        let tagged = fields.text()?;
        let symbolic = fields.text()?;
        // Empty for anything but a commit.
        let time = fields.next()?;
        refs.push(Ref {
            name,
            target: if tagged.is_empty() {
                object
            } else {
                Sha::new(tagged)
            },
            symbolic: (!symbolic.is_empty()).then_some(symbolic),
            time: (!time.is_empty()).then(|| number(time)).transpose()?,
            subject: fields.text()?,
        });
    }
    Ok(Refs(refs))
}

fn records(output: &[u8]) -> impl Iterator<Item = Fields<'_>> {
    // No field here holds a newline: a ref name cannot, and git joins the lines of a subject.
    output
        .split_inclusive(|&byte| byte == b'\n')
        .map(|record| Fields::new(record.strip_suffix(b"\n").unwrap_or(record)))
}

/// `%(ahead-behind)` of every local branch, by the full name of the branch.
pub(super) fn divergences(output: &[u8]) -> Result<HashMap<String, Divergence>, Malformed> {
    records(output)
        .map(|mut fields| Ok((fields.text()?, divergence(fields.next()?)?)))
        .collect()
}

/// Two counts, ahead first.
pub(super) fn divergence(output: &[u8]) -> Result<Divergence, Malformed> {
    let text = text(output);
    let (ahead, behind) = text
        .trim_end()
        .split_once([' ', '\t'])
        .ok_or_else(|| malformed(output))?;
    Ok(Divergence {
        ahead: number(ahead.as_bytes())?,
        behind: number(behind.as_bytes())?,
    })
}

pub(super) fn single_number<T: FromStr>(output: &[u8]) -> Result<T, Malformed> {
    number(output.trim_ascii_end())
}

/// `git ls-files -z`
pub(super) fn paths(output: &[u8]) -> Result<Vec<RepoPath>, Malformed> {
    let mut fields = Fields::new(output);
    let mut paths = Vec::new();
    while !fields.is_empty() {
        paths.push(fields.path()?);
    }
    Ok(paths)
}

/// An entry of `git ls-tree`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct TreeEntry {
    pub(super) path: RepoPath,
    pub(super) object: Sha,
    pub(super) kind: EntryKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EntryKind {
    File,
    Folder,
    LinkOrSubmodule,
}

/// `git ls-tree -z`
pub(super) fn tree_entries(output: &[u8]) -> Result<Vec<TreeEntry>, Malformed> {
    let mut fields = Fields::new(output);
    let mut entries = Vec::new();
    while !fields.is_empty() {
        let entry = fields.next()?;
        // `<mode> <type> <object> TAB <path>`
        let tab = entry.iter().position(|&byte| byte == b'\t');
        let (entry, name) = entry.split_at(tab.ok_or_else(|| malformed(entry))?);
        let [mode, _, object] = columns(entry)?;
        entries.push(TreeEntry {
            path: path(&name[1..]),
            object: Sha::new(text(object)),
            kind: match mode {
                b"040000" => EntryKind::Folder,
                b"120000" | b"160000" => EntryKind::LinkOrSubmodule,
                _ if mode.starts_with(b"100") => EntryKind::File,
                _ => return Err(malformed(entry)),
            },
        });
    }
    Ok(entries)
}

/// Commits without their refs, which git log does not know as exactly as for-each-ref does.
pub(super) fn commits(output: &[u8]) -> Result<Vec<Commit>, Malformed> {
    let mut fields = Fields::new(output);
    let mut commits = Vec::new();
    while !fields.is_empty() {
        commits.push(commit(&mut fields)?);
    }
    Ok(commits)
}

fn commit(fields: &mut Fields) -> Result<Commit, Malformed> {
    Ok(Commit {
        sha: fields.sha()?,
        short: fields.text()?,
        parents: parents(fields)?,
        author: fields.text()?,
        time: number::<Timestamp>(fields.next()?)?,
        refs: Vec::new(),
        subject: fields.text()?,
        body: fields.text()?.trim_end().to_owned(),
    })
}

/// A commit of `git log --raw`, without its refs.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct LoggedCommit {
    pub(super) commit: Commit,
    /// Empty for a merge that has each file as one of its parents has it.
    pub(super) files: Vec<LoggedFile>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct LoggedFile {
    pub(super) path: RepoPath,
    pub(super) source: Option<Source>,
}

/// What git takes a new name for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Source {
    RenamedFrom(RepoPath),
    CopiedFrom(RepoPath),
}

/// `git log --raw -z`
pub(super) fn commits_with_names(output: &[u8]) -> Result<Vec<LoggedCommit>, Malformed> {
    let mut fields = Fields::new(output);
    let mut commits = Vec::new();
    while !fields.is_empty() {
        let commit = commit(&mut fields)?;
        // Between the message and the files stands a newline, or a NUL if the commit is a merge.
        if let [b'\n' | 0, rest @ ..] = fields.rest {
            fields.rest = rest;
        }
        let mut files = Vec::new();
        while fields.rest.starts_with(b":") {
            files.push(logged_file(&mut fields)?);
        }
        commits.push(LoggedCommit { commit, files });
    }
    Ok(commits)
}

/// A line as in `raw_entry`. That of a merge starts with a colon for each parent and has a mode, an
/// object and a letter for each, but only the present name.
fn logged_file(fields: &mut Fields) -> Result<LoggedFile, Malformed> {
    let line = fields.next()?;
    let is_merge = line.starts_with(b"::");
    let status = line.rsplit(|&byte| byte == b' ').next().unwrap_or(line);
    let source = match status.first() {
        Some(b'R') if !is_merge => Some(Source::RenamedFrom(fields.path()?)),
        Some(b'C') if !is_merge => Some(Source::CopiedFrom(fields.path()?)),
        _ => None,
    };
    Ok(LoggedFile {
        path: fields.path()?,
        source,
    })
}

/// A commit of `git log --patch`.
pub(super) struct PatchOf<'a> {
    pub(super) commit: Sha,
    pub(super) parents: Vec<Sha>,
    /// As git printed it. Empty lines can stand around it.
    pub(super) patch: &'a [u8],
}

impl PatchOf<'_> {
    /// What the patch calls the file. None if git wrote the name in quotes, as it does with a few
    /// characters since 2.54, or if there is no patch.
    pub(super) fn path(&self) -> Option<RepoPath> {
        let after = |text: &[u8], mark: &[u8]| {
            let start = text.windows(mark.len()).position(|bytes| bytes == mark)?;
            Some(start + mark.len())
        };
        let name = &self.patch[after(self.patch, b"\n+++ b/")?..];
        let hunk = b"\n@@ -";
        let name = &name[..after(name, hunk)? - hunk.len()];
        // git marks the end of a name with a space in it.
        Some(path(name.strip_suffix(b"\t").unwrap_or(name)))
    }
}

/// Each commit starts with a line of its own: NUL, its name, NUL, its parents, NUL.
pub(super) fn commits_with_patches(output: &[u8]) -> Result<Vec<PatchOf<'_>>, Malformed> {
    let mut commits = Vec::new();
    let mut rest = output;
    while !rest.is_empty() {
        let start = rest.strip_prefix(b"\0").ok_or_else(|| malformed(rest))?;
        let next = start.windows(2).position(|bytes| bytes == b"\n\0");
        let (commit, others) = start.split_at(next.map_or(start.len(), |newline| newline + 1));
        let mut fields = Fields::new(commit);
        commits.push(PatchOf {
            commit: fields.sha()?,
            parents: parents(&mut fields)?,
            patch: fields.rest,
        });
        rest = others;
    }
    Ok(commits)
}

fn parents(fields: &mut Fields) -> Result<Vec<Sha>, Malformed> {
    Ok(fields.text()?.split_whitespace().map(Sha::new).collect())
}

/// One commit and its files.
pub(super) fn commit_with_files(output: &[u8]) -> Result<(Commit, Vec<DiffEntry>), Malformed> {
    let mut fields = Fields::new(output);
    let commit = commit(&mut fields)?;
    // An empty line comes between the message and the files.
    let files = fields.rest.strip_prefix(b"\n").unwrap_or(fields.rest);
    Ok((commit, diff_entries(files)?))
}

/// The first best common ancestor in what `git rev-parse one...other` prints: both commits,
/// then each ancestor after a `^`.
pub(super) fn merge_base(output: &[u8]) -> Result<Option<Sha>, Malformed> {
    Ok(text(output)
        .lines()
        .find_map(|line| line.strip_prefix('^'))
        .map(Sha::new))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ListedWorktree {
    pub(super) path: PathBuf,
    /// None before the first commit.
    pub(super) head: Option<Sha>,
    pub(super) branch: Option<String>,
    /// The repository itself, without a work tree.
    pub(super) bare: bool,
    /// git finds nothing where the worktree should be.
    pub(super) prunable: bool,
}

/// `git worktree list --porcelain -z`: a field for each attribute, and an empty one after each
/// worktree.
pub(super) fn worktrees(output: &[u8]) -> Result<Vec<ListedWorktree>, Malformed> {
    let mut fields = Fields::new(output);
    let mut worktrees = Vec::new();
    while !fields.is_empty() {
        let first = fields.next()?;
        let path = first
            .strip_prefix(b"worktree ")
            .ok_or_else(|| malformed(first))?;
        let mut worktree = ListedWorktree {
            path: OsString::from_vec(path.to_vec()).into(),
            head: None,
            branch: None,
            bare: false,
            prunable: false,
        };
        loop {
            let attribute = text(fields.next()?);
            let (name, value) = attribute.split_once(' ').unwrap_or((&attribute, ""));
            match name {
                "" => break,
                "HEAD" if value.bytes().any(|digit| digit != b'0') => {
                    worktree.head = Some(Sha::new(value));
                }
                "branch" => {
                    let name = value.strip_prefix("refs/heads/").unwrap_or(value);
                    worktree.branch = Some(name.to_owned());
                }
                "bare" => worktree.bare = true,
                "prunable" => worktree.prunable = true,
                // `detached` is a missing branch. `locked` changes nothing here.
                _ => {}
            }
        }
        worktrees.push(worktree);
    }
    Ok(worktrees)
}

/// Whether `git rev-parse --git-dir --git-common-dir` printed the same path twice. The paths
/// are not taken apart, because a path can hold a newline.
pub(super) fn is_twice_the_same(output: &[u8]) -> Result<bool, Malformed> {
    let (first, second) = output.split_at(output.len() / 2);
    Ok(first == second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_of_every_build_of_git() {
        assert_eq!(version(b"git version 2.56.1\n"), Ok((2, 56, 1)));
        assert_eq!(
            version(b"git version 2.50.1 (Apple Git-155)\n"),
            Ok((2, 50, 1))
        );
        assert_eq!(version(b"git version 3.0.0-rc1\n"), Ok((3, 0, 0)));
        assert_eq!(version(b"git version 2.45.GIT\n"), Ok((2, 45, 0)));
        assert_eq!(
            version(b"hub version 2\n"),
            Err(Malformed("hub version 2".to_owned()))
        );
    }
}
