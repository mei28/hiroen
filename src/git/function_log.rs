//! The commits that changed one function.
//!
//! `git log -L` follows lines. Where a function was written in the place of something else, git goes on
//! with the commits about that. Here each way back through the history ends with the commit that added
//! the function.

use std::collections::HashMap;

use super::{
    GitError, Repository,
    command::{self, Read},
    diff,
    file::names_until,
    file_version::{FileVersion, content, version_in},
    function_diff::{Lines, Place, both, no_file, understood},
    parse, past,
    refs::Refs,
};
use crate::{
    functions::{self, Named, Surroundings, indent},
    model::{Function, FunctionCommit, LineKind, Patch, PatchLine, RepoPath, Sha},
    patch,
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
    let commits = commits.map(|(nth, commit)| FunctionCommit {
        commit,
        nth,
        own_lines: None,
    });
    let file_content = || content(top_level, &file.version);
    let outline = repository.functions.of(file, file_content)?;
    let (Some(newest), Some(surroundings)) = (versions.first(), outline.surroundings_of(function))
    else {
        // There is nothing to go by if the first patch is longer than what hiroen reads, or if these
        // lines are no function of the file.
        return Ok(commits.collect());
    };

    let (at, text) = match &newest.text {
        Some(text) => (newest.at.clone(), text.clone()),
        None => {
            let (commit, path) = (tip.clone(), Some(path.clone()));
            let text = Text::of_function(function, &file_content()?);
            (Spot { commit, path }, text)
        }
    };
    let form = Form {
        at,
        text,
        name_line: 0,
        own_lines: None,
        is_inside: true,
        has_kept_name: true,
    };
    let past = Past {
        repository,
        place: Place { tip, path, lines },
        surroundings,
    };
    let (own, goes_on) = past.walk(&versions, form)?;
    let read = versions.iter().map(|version| (&version.at.commit, version));
    let read: HashMap<&Sha, &Version> = read.collect();
    let commits = commits.filter_map(|mut found| {
        let commit = &found.commit;
        let Some(version) = read.get(&commit.sha) else {
            return goes_on.then_some(found);
        };
        if version.text.is_none() && commit.parents.len() < 2 {
            // Since 2.54 git lists some commits that changed only what is right above its lines.
            return None;
        }
        found.own_lines.clone_from(own.get(&commit.sha)?);
        Some(found)
    });
    Ok(commits.collect())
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
    /// What the commit did to the lines that git follows.
    patch: Patch,
    /// Those lines. None for a merge, for which git has no patch.
    text: Option<Text>,
}

impl Version {
    /// Whether the diff has anything to show if it is cut to these lines.
    fn changes(&self, lines: &Lines) -> bool {
        !patch::cut(self.patch.clone(), lines).hunks.is_empty()
    }

    /// Whether the line with this number was there before the commit.
    fn has_kept(&self, line: u32) -> bool {
        let mut lines = self.patch.hunks.iter().flat_map(|hunk| &hunk.lines);
        lines.any(|other| other.kind == LineKind::Context && other.new == line)
    }

    /// Whether the first and the last line were there before, and every line that is gone was deeper
    /// than `outside`, the indentation of the line that names the function. If git follows a function and
    /// nothing else here, it then does so before as well.
    fn is_inside(&self, outside: usize) -> bool {
        let hunks = self.patch.hunks.iter();
        let lines: Vec<&PatchLine> = hunks.flat_map(|hunk| &hunk.lines).collect();
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
            return false;
        };
        let is_kept = |line: &PatchLine| line.kind == LineKind::Context;
        let is_deeper = |text: &str| text.trim().is_empty() || indent(text) > outside;
        let mut gone = lines.iter().filter(|line| line.kind == LineKind::Removed);
        is_kept(first) && is_kept(last) && gone.all(|line| is_deeper(&line.text))
    }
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
        .map(|found| {
            let patch = diff::parsed(found.patch, false);
            Version {
                at: Spot {
                    path: found.path(),
                    commit: found.commit,
                },
                parents: found.parents,
                text: Text::of_patch(&patch),
                patch,
            }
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
    fn of_patch(patch: &Patch) -> Option<Self> {
        let lines = patch.hunks.iter().flat_map(|hunk| &hunk.lines);
        let mut present = lines
            .filter(|line| line.kind != LineKind::Removed)
            .peekable();
        Some(Self {
            start: present.peek()?.new,
            lines: present.map(|line| line.text.clone()).collect(),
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
    /// Those of the function, if there are others.
    own_lines: Option<Lines>,
    /// As [`Version::is_inside`], for all commits between this one and the older one that gets it.
    is_inside: bool,
    /// The line that names the function was there before this commit. Another function can have the same
    /// one, so the same words in an older version are not enough.
    has_kept_name: bool,
}

/// By the commit.
type Own = HashMap<Sha, Option<Lines>>;

/// The way back from a function of the last commit.
struct Past<'a> {
    repository: &'a Repository,
    /// Where the function is in the last commit.
    place: Place<'a>,
    /// Those of the function there. They tell what a few lines of an older version are.
    surroundings: Surroundings,
}

impl Past<'_> {
    /// The commits that changed the function, each with [`FunctionCommit::own_lines`], and whether the
    /// function is older than all of `versions`. `newest` is what it is after all of them.
    fn walk(&self, versions: &[Version], newest: Form) -> Result<(Own, bool), GitError> {
        let mut own = Own::new();
        // By the commit, what its children made of the function.
        let mut later = HashMap::from([(&versions[0].at.commit, vec![newest])]);
        for version in versions {
            let forms = later.remove(&version.at.commit).unwrap_or_default();
            // Without one, a newer commit has added the function, and this is about what was there.
            let Some(form) = self.form_in(version, &forms)? else {
                continue;
            };
            let own_lines = version.text.as_ref().and(form.own_lines.clone());
            // Otherwise it is about another one that git follows too.
            if own_lines
                .as_ref()
                .is_none_or(|lines| version.changes(lines))
            {
                own.insert(version.at.commit.clone(), own_lines);
            }
            for parent in &version.parents {
                later.entry(parent).or_default().push(form.clone());
            }
        }
        Ok((own, !later.is_empty()))
    }

    fn form(&self, version: &Version, text: Text, name_line: usize, later: &Form) -> Form {
        let has_others = !later.is_inside || later.own_lines.is_some();
        let own_lines = has_others.then(|| {
            let start = text.start + name_line as u32;
            let mut functions = self.functions(&text).into_iter();
            functions.find(|function| *function.lines.start() == start)
        });
        let all = text.start..=text.start + text.lines.len() as u32 - 1;
        let own_lines = own_lines.flatten().map(|function| function.lines);
        Form {
            at: version.at.clone(),
            is_inside: version.is_inside(indent(&text.lines[name_line])),
            has_kept_name: version.has_kept(text.start + name_line as u32),
            own_lines: own_lines.filter(|lines| *lines != all),
            text,
            name_line,
        }
    }

    /// The function in an older version, if one of the `later` forms came from there. A merge hands on
    /// the later one, because git does not say what it has itself.
    fn form_in(&self, version: &Version, later: &[Form]) -> Result<Option<Form>, GitError> {
        let Some(text) = &version.text else {
            return Ok(later.first().map(|form| Form {
                is_inside: false,
                has_kept_name: false,
                ..form.clone()
            }));
        };
        for later in later {
            let line = &later.text.lines[later.name_line];
            let form = match (text.only(line), later.text.only(line)) {
                (Some(name_line), Some(_)) if later.has_kept_name => {
                    Some(self.form(version, text.clone(), name_line, later))
                }
                _ => self.form_before(later, version, text)?,
            };
            if form.is_some() {
                return Ok(form);
            }
        }
        Ok(None)
    }

    /// The function in the `text` of an older commit, if it was there. An open page would follow it to
    /// its `later` form in the same way.
    fn form_before(
        &self,
        later: &Form,
        version: &Version,
        text: &Text,
    ) -> Result<Option<Form>, GitError> {
        let (old, new) = both(|| self.content(&version.at), || self.content(&later.at));
        let (old, new) = (old?, new?);
        let mut new_functions = self.functions(&later.text);
        let name_line = later.text.start + later.name_line as u32;
        let is_later = |function: &&Function| *function.lines.start() == name_line;
        let Some(later_function) = new_functions.iter().find(is_later).cloned() else {
            return Ok(None);
        };
        let named = later.text.named(&later_function);
        let text = self.with_name_line(text, &old, named);
        let old_functions = self.functions(&text);
        // One of the same name can have more of the old lines. Then the later one is another function.
        for namesake in self.namesakes_near(&text, &old, &new, named) {
            if new_functions
                .iter()
                .all(|known| known.lines.start() != namesake.lines.start())
            {
                new_functions.push(namesake);
            }
        }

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
        let name_line = (*function.lines.start() - text.start) as usize;
        Ok(Some(self.form(version, text, name_line, later)))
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
        let above = self.surroundings.namesakes(&lines, 0..first, named).next();
        let Some(above) = above.filter(|above| above.lines.contains(&text.start)) else {
            return text.clone();
        };
        let start = *above.lines.start();
        let above_it = &lines[start as usize - 1..first];
        let above_it = above_it.iter().map(|line| (*line).to_owned());
        Text {
            start,
            lines: above_it.chain(text.lines.iter().cloned()).collect(),
        }
    }

    /// The functions of the `new` file with this name, in the lines that are there for the `text` of the
    /// `old` one.
    fn namesakes_near(&self, text: &Text, old: &[u8], new: &[u8], named: Named) -> Vec<Function> {
        let end = text.start + text.lines.len() as u32 - 1;
        let Some(place) = functions::follow_lines(&(text.start..=end), old, new) else {
            return Vec::new();
        };
        let new = String::from_utf8_lossy(new);
        let lines: Vec<&str> = new.lines().collect();
        let place = *place.start() as usize - 1..*place.end() as usize;
        self.surroundings.namesakes(&lines, place, named).collect()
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
