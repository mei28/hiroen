//! The commits that changed one function.
//!
//! `git log -L` follows lines. Where a function was written in the place of something else, git goes on
//! with the commits about that. Here each way back through the history ends with the commit that added
//! the function.

use std::collections::{HashMap, HashSet};

use super::{
    GitError, Repository,
    command::{self, Read},
    diff,
    file::names_until,
    file_version::{FileVersion, content, version_in},
    function_diff::{Place, both, no_file, understood},
    parse, past,
    refs::Refs,
};
use crate::{
    functions::{self, Named, Surroundings},
    model::{Function, FunctionCommit, LineKind, RepoPath, Sha},
};

/// Newest first. `function` is that of `file` in the commit `tip`.
pub(super) fn read(
    repository: &Repository,
    refs: &Refs,
    tip: &Sha,
    file: &FileVersion,
    function: &Function,
) -> Result<Vec<FunctionCommit>, GitError> {
    let top_level = repository.top_level();
    let (path, lines) = (&file.path, &function.lines);
    let (commits, versions) = both(
        || past::commits(top_level, refs, Read::LinesLog { tip, path, lines }),
        || versions(repository, Read::LinesPast { tip, path, lines }),
    );
    let (commits, versions) = (commits?, versions?);
    let commits = commits.into_iter().enumerate();
    let commits = commits.map(|(nth, commit)| FunctionCommit { commit, nth });
    let file_content = || content(top_level, &file.version);
    let outline = repository.functions.of(file, file_content)?;
    let (Some(newest), Some(surroundings)) = (versions.first(), outline.surroundings_of(function))
    else {
        // There is nothing to go by if the first patch is longer than what hiroen reads, or if these
        // lines are no function of the file.
        return Ok(commits.collect());
    };

    let form = match &newest.text {
        Some(text) => Form {
            at: newest.at.clone(),
            text: text.clone(),
            name_line: 0,
        },
        None => Form {
            at: Spot {
                commit: tip.clone(),
                path: Some(path.clone()),
            },
            text: Text::of_function(function, &file_content()?),
            name_line: 0,
        },
    };
    let past = Past {
        repository,
        place: Place { tip, path, lines },
        surroundings,
    };
    let (own, goes_on) = past.walk(&versions, form)?;
    let read: HashSet<&Sha> = versions.iter().map(|version| &version.at.commit).collect();
    let is_own = |commit: &Sha| own.contains(commit) || goes_on && !read.contains(commit);
    Ok(commits.filter(|found| is_own(&found.commit.sha)).collect())
}

/// Some lines of a file that follow each other.
#[derive(Clone)]
struct Text {
    /// The number of the first one in the file.
    start: u32,
    lines: Vec<String>,
}

/// A commit, and the name of the file there if it is known.
#[derive(Clone)]
struct Spot {
    commit: Sha,
    path: Option<RepoPath>,
}

/// The file in one of the commits that git lists.
struct Version {
    at: Spot,
    /// Among the commits that git lists.
    parents: Vec<Sha>,
    /// The lines that git follows there. None for a merge, for which git has no patch.
    text: Option<Text>,
}

/// Newest first. The last ones are missing if all patches together are longer than what hiroen reads.
fn versions(repository: &Repository, read: Read) -> Result<Vec<Version>, GitError> {
    let answer = command::run_at_most(repository.top_level(), read, diff::MAX_BYTES)?;
    // The answer can be cut in the line that names a commit.
    let whole = if answer.cut {
        diff::whole_lines(&answer.bytes)
    } else {
        &answer.bytes
    };
    let found = understood(read, parse::commits_with_patches(whole))?;
    let mut versions: Vec<Version> = found
        .into_iter()
        .map(|found| Version {
            at: Spot {
                path: found.path(),
                commit: found.commit,
            },
            parents: found.parents,
            text: Text::of_patch(found.patch),
        })
        .collect();
    if answer.cut {
        // The end of its patch is missing.
        versions.pop();
    }
    Ok(versions)
}

impl Text {
    /// The new side of a patch of `git log -L`, which has nothing but the lines that git follows.
    fn of_patch(patch: &[u8]) -> Option<Self> {
        let patch = diff::parsed(patch, false);
        let lines = patch.hunks.into_iter().flat_map(|hunk| hunk.lines);
        let mut present = lines
            .filter(|line| line.kind != LineKind::Removed)
            .peekable();
        Some(Self {
            start: present.peek()?.new,
            lines: present.map(|line| line.text).collect(),
        })
    }

    fn of_function(function: &Function, content: &[u8]) -> Self {
        let (first, last) = function.lines.clone().into_inner();
        let text = String::from_utf8_lossy(content);
        let lines = text.lines().skip(first as usize - 1);
        Self {
            start: first,
            lines: lines
                .take((last - first + 1) as usize)
                .map(str::to_owned)
                .collect(),
        }
    }

    /// `function` is one of these lines.
    fn named<'a>(&'a self, function: &'a Function) -> Named<'a> {
        Named {
            name: &function.name,
            line: &self.lines[(*function.lines.start() - self.start) as usize],
        }
    }

    /// The index of the line, if it is there just once.
    fn only(&self, line: &str) -> Option<usize> {
        let mut same = (0..self.lines.len()).filter(|&index| self.lines[index] == line);
        let first = same.next()?;
        same.next().is_none().then_some(first)
    }
}

/// What the function was in some commit.
#[derive(Clone)]
struct Form {
    at: Spot,
    /// The lines that git follows there. Others can be around the function.
    text: Text,
    /// The index of the line that names the function.
    name_line: usize,
}

/// The way back from a function of the last commit.
struct Past<'a> {
    repository: &'a Repository,
    /// Where the function is in the last commit.
    place: Place<'a>,
    /// Those of the function there. They tell what a few lines of an older version are.
    surroundings: Surroundings,
}

impl Past<'_> {
    /// The commits that changed the function, and whether it is older than all of `versions`. `newest`
    /// is what it is after all of them.
    fn walk(&self, versions: &[Version], newest: Form) -> Result<(HashSet<Sha>, bool), GitError> {
        let mut own = HashSet::new();
        // By the commit, what its children made of the function.
        let mut later = HashMap::from([(&versions[0].at.commit, vec![newest])]);
        for version in versions {
            let forms = later.remove(&version.at.commit).unwrap_or_default();
            // Without one, a newer commit has added the function, and this is about what was there.
            let Some(form) = self.form_in(version, forms)? else {
                continue;
            };
            own.insert(version.at.commit.clone());
            for parent in &version.parents {
                later.entry(parent).or_default().push(form.clone());
            }
        }
        Ok((own, !later.is_empty()))
    }

    /// The function in an older version, if one of the `later` forms came from there. A merge hands on
    /// the later one, because git does not say what it has itself.
    fn form_in(&self, version: &Version, later: Vec<Form>) -> Result<Option<Form>, GitError> {
        let Some(text) = &version.text else {
            return Ok(later.into_iter().next());
        };
        for later in &later {
            let line = &later.text.lines[later.name_line];
            let form = match (text.only(line), later.text.only(line)) {
                (Some(name_line), Some(_)) => Some(Form {
                    at: version.at.clone(),
                    text: text.clone(),
                    name_line,
                }),
                _ => self.form_before(later, &version.at, text)?,
            };
            if form.is_some() {
                return Ok(form);
            }
        }
        Ok(None)
    }

    /// The function in the `text` of an older commit, if it was there. An open page would follow it to
    /// its `later` form in the same way.
    fn form_before(&self, later: &Form, at: &Spot, text: &Text) -> Result<Option<Form>, GitError> {
        let (old, new) = both(|| self.content(at), || self.content(&later.at));
        let (old, new) = (old?, new?);
        let new_functions = self.functions(&later.text);
        let name_line = later.text.start + later.name_line as u32;
        let is_later = |function: &&Function| *function.lines.start() == name_line;
        let Some(later_function) = new_functions.iter().find(is_later) else {
            return Ok(None);
        };
        let text = self.with_name_line(text, &old, later.text.named(later_function));
        let old_functions = self.functions(&text);

        let old = functions::Version {
            content: &old,
            functions: &old_functions,
        };
        let new = functions::Version {
            content: &new,
            functions: &new_functions,
        };
        let became_it = |function: &&Function| {
            functions::follow(function, old, new).is_some_and(|heir| is_later(&heir))
        };
        let Some(function) = old_functions.iter().find(became_it) else {
            return Ok(None);
        };
        let is_another = function.name != later_function.name && {
            let content = String::from_utf8_lossy(new.content);
            self.surroundings
                .is_named_in(&content, text.named(function))
        };
        if is_another {
            // It is still there, and the later one was split off from it.
            return Ok(None);
        }
        Ok(Some(Form {
            at: at.clone(),
            name_line: (*function.lines.start() - text.start) as usize,
            text,
        }))
    }

    /// git can lose the first lines of a function in a commit that rewrote them. Then the one that names
    /// it stands above the `text`.
    fn with_name_line(&self, text: &Text, content: &[u8], named: Named) -> Text {
        let has_name = |function: &Function| function.name == named.name;
        if self.functions(text).iter().any(has_name) {
            return text.clone();
        }
        let content = String::from_utf8_lossy(content);
        let lines: Vec<&str> = content.lines().collect();
        let first = text.start as usize - 1;
        let Some(above) = self.surroundings.start_above(&lines, first, named) else {
            return text.clone();
        };
        let above_it = lines[above..first].iter().map(|line| (*line).to_owned());
        Text {
            start: above as u32 + 1,
            lines: above_it.chain(text.lines.iter().cloned()).collect(),
        }
    }

    /// The functions among some lines of an older version of the file.
    fn functions(&self, text: &Text) -> Vec<Function> {
        let mut functions = self.surroundings.functions_in(&text.lines.join("\n"));
        for function in &mut functions {
            let (first, last) = function.lines.clone().into_inner();
            function.lines = first + text.start - 1..=last + text.start - 1;
        }
        functions
    }

    /// The whole file.
    fn content(&self, at: &Spot) -> Result<Vec<u8>, GitError> {
        let top_level = self.repository.top_level();
        let Place { tip, path, .. } = self.place;
        let find = |names: &[&RepoPath]| version_in(top_level, &at.commit, names);
        let mut file = find(&[at.path.as_ref().unwrap_or(path)])?;
        if file.is_none() {
            // This walks the whole history once more.
            let names = names_until(top_level, tip, path)?;
            file = find(&names.iter().collect::<Vec<_>>())?;
        }
        let file = file.ok_or_else(|| no_file(&at.commit))?;
        content(top_level, &file.version)
    }
}
