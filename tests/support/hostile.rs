//! A repository whose configuration tries to make every reading command write, start a program,
//! connect, or answer in another form.

use std::{
    collections::BTreeMap,
    fs,
    net::{SocketAddr, TcpListener},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, symlink},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, SystemTime},
};

use hiroen::{
    git::{GitError, Repository},
    model::{
        Answer, ChangeKind, ChangedFile, DiffLine, DiffRange, DiffTarget, LineKind, Lineage,
        Origin, Patch, Query, RepoPath, Sha,
    },
};

use super::{Fixture, write_script};

pub struct Hostile {
    pub fixture: Fixture,
    /// Every program that is started by a setting leaves a file here.
    marks: tempfile::TempDir,
    /// Whether somebody has connected to the only remote.
    contacted: Arc<AtomicBool>,
    /// The commit whose old file is missing from the partial clone.
    pub incomplete: Sha,
}

impl Hostile {
    /// Everything a query can meet, still without a hostile setting.
    pub fn new() -> Self {
        let fixture = Fixture::new();
        fixture.write(
            ".gitattributes",
            "*.textconv diff=textconv\n*.driver diff=driver\n\
             textconv*.rs diff=textconv\ndriver*.rs diff=driver\n",
        );
        fixture.write("missing", "only the remote has this\n");
        fixture.commit("始まり");
        let missing = fixture.sha("HEAD:missing");
        fixture.write("missing", "changed\n");
        let incomplete = fixture.commit("incomplete");

        fixture.write("moved", "1\n2\n3\n\n5\n6\n7\n");
        fixture.write("stale", "same\n");
        fixture.write("--output=file", "1\n");
        fixture.write("a.textconv", "1\n");
        fixture.write("b.driver", "1\n");
        fixture.write("深い/file", "1\n2\n3\n\n5\n6\n7\n8\n9\n10\n11\n12\n13\n");
        write_sources(&fixture, "", "1", "7");
        fixture.commit("two");
        fixture.git(&["switch", "--quiet", "--create", "side"]);
        fixture.write("side.textconv", "1\n");
        fixture.write("side.driver", "1\n");
        for name in SOURCES {
            fixture.git(&["mv", &source(name, ""), &source(name, "-renamed")]);
        }
        write_sources(&fixture, "-renamed", "1", "seven");
        fixture.commit("side");
        fixture.git(&["switch", "--quiet", "main"]);
        write_sources(&fixture, "", "one", "7");
        fixture.commit("signed");
        sign_head(&fixture);
        fixture.git(&["merge", "--quiet", "side", "--message", "merge"]);
        fixture.git(&["branch", "ahead"]);
        fixture.git(&["update-ref", "refs/heads/--output=branch", "HEAD^"]);
        fixture.git(&["update-ref", "refs/remotes/origin/main", "HEAD~2"]);

        let module = fixture.outside().join("module");
        fixture.git(&["init", "--quiet", module.to_str().unwrap()]);
        fs::write(module.join("stale"), "same\n").unwrap();
        for arguments in [
            &["add", "."][..],
            &["commit", "--quiet", "--message", "module"],
        ] {
            assert!(fixture.git_in(&module, arguments).status.success());
        }
        fixture.git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "--quiet",
            "add",
            "../module",
        ]);
        write_sources(&fixture, "-renamed", "one!", "seven");
        fixture.commit("submodule");
        fixture.git(&["worktree", "add", "--quiet", "../tree", "ahead"]);

        let (remote, contacted) = listen();
        let hostile = Self {
            fixture,
            marks: tempfile::tempdir().unwrap(),
            contacted,
            incomplete,
        };
        hostile.make_a_partial_clone(&missing, remote);
        hostile.change_the_work_tree();
        hostile
    }

    fn change_the_work_tree(&self) {
        let fixture = &self.fixture;
        fixture.git(&["mv", "moved", "深い/moved"]);
        fixture.write("深い/moved", "1\n2\n3\n\n5\n6\n7\n8\n");
        fixture.write("深い/file", "one\n2\n3\n\n5\n6\n7\n8\n9\n10\n11\n12\n13!\n");
        fixture.write("--output=file", "2\n");
        fixture.write("a.textconv", "2\n");
        fixture.write("b.driver", "2\n");
        fixture.write("untracked", "1\n");
        symlink("深い/file", self.fixture.root().join("symlink")).unwrap();
        fixture.write("module/untracked", "");
        let tree = fixture.outside().join("tree");
        let moved = fixture.git_in(&tree, &["mv", "moved", "elsewhere"]);
        assert!(moved.status.success());
        self.make_the_index_stale();
    }

    /// Changes only the time of files, in all three work trees. git reads them again and then
    /// likes to write the new times to the index.
    pub fn make_the_index_stale(&self) {
        for path in ["repo/stale", "repo/module/stale", "tree/stale"] {
            let file = fs::File::options()
                .write(true)
                .open(self.fixture.outside().join(path))
                .unwrap();
            // git compares whole seconds.
            let time = file.metadata().unwrap().modified().unwrap() - Duration::from_secs(1000);
            file.set_modified(time).unwrap();
        }
    }

    fn make_a_partial_clone(&self, missing: &Sha, remote: SocketAddr) {
        let (directory, file) = missing.as_str().split_at(2);
        let object = Path::new(".git/objects").join(directory).join(file);
        fs::remove_file(self.fixture.root().join(object)).unwrap();
        let url = format!("git://{remote}/repository");
        for (key, value) in [
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
            ("remote.origin.url", url.as_str()),
            ("remote.origin.promisor", "true"),
            ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
            ("branch.main.remote", "origin"),
            ("branch.main.merge", "refs/heads/main"),
        ] {
            self.fixture.git(&["config", key, value]);
        }
    }

    /// Adds every setting that hiroen has to resist.
    pub fn configure(&self) {
        let hooks = self.marks.path().join("hooks");
        fs::create_dir(&hooks).unwrap();
        self.program("hooks/post-index-change", "hook", "");
        let order = self.marks.path().join("order");
        fs::write(&order, "深い/*\n").unwrap();
        let external = self.program("programs-external", "external", "");
        let driver = self.program("programs-driver", "driver", "");
        let textconv = self.program("programs-textconv", "textconv", "cat \"$1\"");
        let fsmonitor = self.program("programs-fsmonitor", "fsmonitor", "exit 1");
        let gpg = self.program("programs-gpg", "gpg", "exit 1");
        for (key, value) in [
            ("core.fsmonitor", fsmonitor.as_str()),
            ("core.hooksPath", hooks.to_str().unwrap()),
            ("core.untrackedCache", "true"),
            ("diff.external", &external),
            ("diff.driver.command", &driver),
            ("diff.textconv.textconv", &textconv),
            ("diff.textconv.cacheTextconv", "true"),
            ("diff.orderFile", order.to_str().unwrap()),
            ("gpg.program", &gpg),
            ("log.showSignature", "true"),
            // The rest changes what the parsers read.
            ("color.ui", "always"),
            ("color.diff", "always"),
            ("color.status", "always"),
            ("column.ui", "always"),
            ("core.quotePath", "true"),
            ("diff.context", "0"),
            ("diff.interHunkContext", "100"),
            ("diff.mnemonicPrefix", "true"),
            ("diff.noPrefix", "true"),
            ("diff.relative", "true"),
            ("diff.renames", "false"),
            ("diff.submodule", "log"),
            ("diff.suppressBlankEmpty", "true"),
            ("diff.wsErrorHighlight", "all"),
            ("format.pretty", "full"),
            ("i18n.logOutputEncoding", "UTF-16"),
            ("log.abbrevCommit", "false"),
            ("log.decorate", "full"),
            ("log.diffMerges", "remerge"),
            ("log.follow", "true"),
            ("log.showRoot", "false"),
            ("status.aheadBehind", "false"),
            ("status.branch", "false"),
            ("status.relativePaths", "true"),
            ("status.renames", "false"),
            ("status.short", "true"),
            ("status.showStash", "true"),
            ("status.showUntrackedFiles", "no"),
            ("status.submoduleSummary", "true"),
        ] {
            self.fixture.git(&["config", key, value]);
        }
        let in_module = self.program("programs-module", "fsmonitor-of-submodule", "exit 1");
        let module = self.fixture.root().join("module");
        let configured = self
            .fixture
            .git_in(&module, &["config", "core.fsmonitor", &in_module]);
        assert!(configured.status.success());
    }

    /// A program that leaves `mark` behind when it is started.
    fn program(&self, name: &str, mark: &str, rest: &str) -> String {
        let path = self.marks.path().join(name);
        let mark = self.marks.path().join(format!("started-{mark}"));
        write_script(&path, &format!(": > '{}'\n{rest}", mark.display()));
        path.into_os_string().into_string().unwrap()
    }

    /// The programs started since the last call.
    pub fn started(&self) -> Vec<String> {
        let mut started = Vec::new();
        for entry in fs::read_dir(self.marks.path()).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            if let Some(program) = name.strip_prefix("started-") {
                started.push(program.to_owned());
                fs::remove_file(entry.path()).unwrap();
            }
        }
        started.sort();
        started
    }

    pub fn was_contacted(&self) -> bool {
        self.contacted.load(Ordering::SeqCst)
    }
}

/// One is read with a textconv driver and the other with a diff driver.
const SOURCES: [&str; 2] = ["textconv", "driver"];

fn source(name: &str, suffix: &str) -> String {
    format!("{name}{suffix}.rs")
}

/// The function `sweep` goes from line 5 to 13.
fn write_sources(fixture: &Fixture, suffix: &str, first: &str, last: &str) {
    for name in SOURCES {
        let content = format!(
            "fn rake() {{\n    1;\n}}\n\n\
             fn sweep() {{\n    {first};\n    2;\n    3;\n    4;\n    5;\n    6;\n    {last};\n}}\n"
        );
        fixture.write(source(name, suffix), content);
    }
}

/// A server that remembers every connection and closes it at once.
fn listen() -> (SocketAddr, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let contacted = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&contacted);
    thread::spawn(move || {
        for connection in listener.incoming() {
            seen.store(true, Ordering::SeqCst);
            drop(connection);
        }
    });
    (address, contacted)
}

/// Puts a signature on the last commit. Nobody could verify it, but git starts gpg to try.
fn sign_head(fixture: &Fixture) {
    let object = fixture.git(&["cat-file", "commit", "HEAD"]);
    let signature = "gpgsig -----BEGIN PGP SIGNATURE-----\n \n no\n -----END PGP SIGNATURE-----\n";
    let signed = object.replacen("\n\n", &format!("\n{signature}\n"), 1);
    let file = fixture.outside().join("signed");
    fs::write(&file, signed).unwrap();
    let file = file.to_str().unwrap();
    let commit = fixture.git(&["hash-object", "-t", "commit", "-w", file]);
    fixture.git(&["reset", "--quiet", "--hard", commit.trim_end()]);
}

/// What there is to know about one file: its kind, mode, time of change and content.
type Entry = (u32, SystemTime, Vec<u8>);

/// Everything below `directory`. The times of the directories show even a file that was
/// created and removed again, such as a lock.
pub fn snapshot(directory: &Path) -> BTreeMap<PathBuf, Entry> {
    let mut found = BTreeMap::new();
    let mut left = vec![directory.to_owned()];
    while let Some(path) = left.pop() {
        let metadata = fs::symlink_metadata(&path).unwrap();
        let content = if metadata.is_dir() {
            left.extend(
                fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
            Vec::new()
        } else if metadata.is_symlink() {
            fs::read_link(&path)
                .unwrap()
                .as_os_str()
                .as_bytes()
                .to_vec()
        } else {
            fs::read(&path).unwrap()
        };
        let entry = (metadata.mode(), metadata.modified().unwrap(), content);
        found.insert(path, entry);
    }
    found
}

/// Asks every query that the pages of this repository can lead to.
pub fn ask_everything(repository: &Repository) -> Vec<(Query, Result<Answer, GitError>)> {
    let mut answers = Vec::new();
    let mut left = vec![Query::Contents, Query::History, Query::Overview];
    while let Some(query) = left.pop() {
        let answer = repository.answer(&query);
        match &answer {
            Ok(Answer::Overview(overview)) => {
                left.extend(uncommitted(&overview.changes, &overview.work_tree));
                left.extend(overview.changes.iter().flat_map(|file| {
                    about_file(&file.path, file.old_path.as_ref().unwrap_or(&file.path))
                }));
                let branches = overview.branches.iter();
                left.extend(branches.map(|branch| Query::Branch(branch.name.clone())));
                let worktrees = overview.worktrees.iter();
                left.extend(worktrees.map(|worktree| Query::Worktree(worktree.path.clone())));
            }
            Ok(Answer::History(commits)) => {
                left.extend(
                    commits
                        .iter()
                        .map(|commit| Query::Commit(commit.sha.clone())),
                );
            }
            Ok(Answer::Commit(detail)) => {
                let range = DiffRange::Commit(detail.commit.sha.clone());
                left.extend(detail.files.iter().map(|file| diff(file, range.clone())));
            }
            Ok(Answer::Branch(detail)) => left.extend(since_base(&detail.lineage)),
            Ok(Answer::Worktree(detail)) => {
                left.extend(uncommitted(&detail.changes, &detail.path));
                left.extend(since_base(&detail.lineage));
            }
            Ok(Answer::Contents(contents)) => {
                let tracked = contents.tracked.iter();
                left.extend(tracked.flat_map(|path| about_file(path, path)));
            }
            Ok(Answer::File(commits)) => {
                left.extend(commits.iter().map(|found| {
                    Query::Diff(DiffTarget {
                        path: found.path.clone(),
                        old_path: found.old_path.clone(),
                        range: DiffRange::Commit(found.commit.sha.clone()),
                    })
                }));
            }
            Ok(Answer::Functions(functions)) => {
                let Query::Functions { path, committed_as } = &query else {
                    panic!("{query:?} is not about functions");
                };
                left.extend(functions.iter().map(|seen| Query::Function {
                    path: path.clone(),
                    committed_as: committed_as.clone(),
                    seen: seen.clone(),
                }));
            }
            Ok(Answer::Function(detail)) => {
                left.extend(detail.commits.iter().map(|found| {
                    Query::Diff(DiffTarget {
                        path: detail.path.clone(),
                        old_path: None,
                        range: DiffRange::Function {
                            tip: detail.tip.clone(),
                            lines: detail.function.lines.clone(),
                            commit: found.commit.sha.clone(),
                            nth: found.nth,
                            own_lines: found.own_lines.clone(),
                        },
                    })
                }));
            }
            Ok(Answer::Diff(patch)) => {
                let Query::Diff(target) = &query else {
                    panic!("{query:?} has no diff");
                };
                left.extend(histories_from(target, patch));
            }
            Ok(Answer::HistoryOf(_)) | Err(_) => {}
        }
        answers.push((query, answer));
    }
    answers
}

/// What a person can ask from the diff of a file: where its history is, and that of the first line of each
/// kind. The diff of a function has its page below it.
fn histories_from(target: &DiffTarget, patch: &Patch) -> Vec<Query> {
    if matches!(target.range, DiffRange::Function { .. }) {
        return Vec::new();
    }
    let lines: Vec<_> = patch
        .hunks
        .iter()
        .flat_map(|hunk| (0..hunk.lines.len()).map(move |index| (hunk, index)))
        .collect();
    let first = |kind| {
        let mut lines = lines.iter();
        let (hunk, index) = lines.find(|(hunk, index)| hunk.lines[*index].kind == kind)?;
        Some(DiffLine {
            hunk: (*hunk).clone(),
            index: *index,
        })
    };
    let kinds = [LineKind::Added, LineKind::Removed, LineKind::Context];
    let lines = kinds.into_iter().filter_map(first).map(Some);
    let origin = |line| Origin {
        target: target.clone(),
        line,
        page: None,
    };
    let origins = [None].into_iter().chain(lines).map(origin);
    origins
        .map(|origin| Query::HistoryOf(origin.into()))
        .collect()
}

/// What the page of a file asks.
fn about_file(path: &RepoPath, committed_as: &RepoPath) -> [Query; 2] {
    let (path, committed_as) = (path.clone(), committed_as.clone());
    [
        Query::File {
            path: path.clone(),
            committed_as: committed_as.clone(),
        },
        Query::Functions { path, committed_as },
    ]
}

fn uncommitted(files: &[ChangedFile], work_tree: &Path) -> Vec<Query> {
    let query = |file: &ChangedFile| {
        let work_tree = work_tree.to_owned();
        let range = match file.kind {
            ChangeKind::Untracked => DiffRange::Untracked { work_tree },
            _ => DiffRange::Uncommitted { work_tree },
        };
        diff(file, range)
    };
    files.iter().map(query).collect()
}

fn since_base(lineage: &Lineage) -> Vec<Query> {
    let Some(since_base) = &lineage.since_base else {
        return Vec::new();
    };
    let range = DiffRange::Between {
        old: since_base.merge_base.clone(),
        new: since_base.tip.clone(),
    };
    let files = since_base.files.iter();
    files.map(|file| diff(file, range.clone())).collect()
}

fn diff(file: &ChangedFile, range: DiffRange) -> Query {
    Query::Diff(DiffTarget {
        path: file.path.clone(),
        old_path: file.old_path.clone(),
        range,
    })
}
