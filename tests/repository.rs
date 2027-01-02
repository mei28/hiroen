//! What [`Repository`] answers about repositories made with the real git.

mod support;

use std::{
    ffi::OsString,
    fs,
    ops::RangeInclusive,
    os::unix::{
        ffi::OsStringExt,
        fs::{PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
};

use hiroen::{
    git::{GitError, Repository},
    model::{
        Answer, Branch, BranchDetail, ChangeKind, ChangedFile, Churn, Commit, CommitDetail,
        Contents, Destination, DiffLine, DiffRange, DiffTarget, Divergence, FileCommit, FileName,
        Function, FunctionCommit, FunctionDetail, Head, LineKind, Lineage, Origin, Overview, Patch,
        PatchLine, Query, RECENT_COMMITS, RefLabel, RepoPath, SeenFunction, Sha, SinceBase,
        Standing, Worktree, WorktreeDetail, WorktreeState,
    },
};
use support::{
    FIRST_COMMIT, Fixture, HOUR,
    hostile::{Hostile, ask_everything, snapshot},
    in_environment, write_script,
};

fn overview(repository: &Repository) -> Overview {
    match repository.answer(&Query::Overview).unwrap() {
        Answer::Overview(overview) => overview,
        other => panic!("{other:?}"),
    }
}

fn history(repository: &Repository) -> Vec<Commit> {
    match repository.answer(&Query::History).unwrap() {
        Answer::History(commits) => commits,
        other => panic!("{other:?}"),
    }
}

fn contents(repository: &Repository) -> Contents {
    match repository.answer(&Query::Contents).unwrap() {
        Answer::Contents(contents) => contents,
        other => panic!("{other:?}"),
    }
}

fn commit_detail(repository: &Repository, sha: &Sha) -> CommitDetail {
    match repository.answer(&Query::Commit(sha.clone())).unwrap() {
        Answer::Commit(detail) => detail,
        other => panic!("{other:?}"),
    }
}

fn branch_detail(repository: &Repository, name: &str) -> BranchDetail {
    match repository.answer(&Query::Branch(name.to_owned())).unwrap() {
        Answer::Branch(detail) => detail,
        other => panic!("{other:?}"),
    }
}

fn worktree_detail(repository: &Repository, path: &Path) -> WorktreeDetail {
    match repository.answer(&Query::Worktree(path.into())).unwrap() {
        Answer::Worktree(detail) => detail,
        other => panic!("{other:?}"),
    }
}

fn diff(repository: &Repository, file: &ChangedFile, range: DiffRange) -> Patch {
    let target = DiffTarget {
        path: file.path.clone(),
        old_path: file.old_path.clone(),
        range,
    };
    match repository.answer(&Query::Diff(target)).unwrap() {
        Answer::Diff(patch) => patch,
        other => panic!("{other:?}"),
    }
}

/// The last commit against the files on disk, where the repository was opened.
fn uncommitted(repository: &Repository) -> DiffRange {
    DiffRange::Uncommitted {
        work_tree: repository.top_level().to_owned(),
    }
}

/// Nothing against an untracked file on disk, where the repository was opened.
fn untracked(repository: &Repository) -> DiffRange {
    DiffRange::Untracked {
        work_tree: repository.top_level().to_owned(),
    }
}

/// The lines of a patch as git writes them.
fn written(patch: &Patch) -> Vec<String> {
    patch
        .hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .map(written_line)
        .collect()
}

fn written_line(line: &PatchLine) -> String {
    let marker = match line.kind {
        LineKind::Context => ' ',
        LineKind::Added => '+',
        LineKind::Removed => '-',
    };
    format!("{marker}{}", line.text)
}

fn subjects(commits: &[Commit]) -> Vec<&str> {
    commits
        .iter()
        .map(|commit| commit.subject.as_str())
        .collect()
}

fn lines(added: u32, removed: u32) -> Churn {
    Churn::Lines { added, removed }
}

fn change(kind: ChangeKind, path: &str, churn: Churn) -> ChangedFile {
    ChangedFile {
        path: RepoPath::new(path),
        old_path: None,
        kind,
        staged: false,
        churn,
    }
}

fn staged(file: ChangedFile) -> ChangedFile {
    ChangedFile {
        staged: true,
        ..file
    }
}

#[test]
fn finds_the_top_of_the_work_tree_from_a_directory_inside() {
    let fixture = Fixture::new();
    fixture.write("深い/場所/file", "");

    let repository = Repository::discover(&fixture.root().join("深い/場所")).unwrap();

    assert_eq!(repository.top_level(), fixture.root());
}

#[test]
fn says_why_a_directory_outside_a_repository_cannot_be_opened() {
    let fixture = Fixture::new();

    let Err(GitError::Failed { message, .. }) = Repository::discover(&fixture.outside()) else {
        panic!("a directory outside a repository was opened");
    };

    assert!(message.contains("not a git repository"), "{message}");
}

#[test]
fn does_not_open_a_repository_without_a_work_tree() {
    let fixture = Fixture::new();
    fixture.git(&["init", "--quiet", "--bare", "../bare.git"]);

    let Err(GitError::Failed { message, .. }) =
        Repository::discover(&fixture.outside().join("bare.git"))
    else {
        panic!("a bare repository was opened");
    };

    assert!(message.contains("must be run in a work tree"), "{message}");
}

/// The `.git` file can go before the folder, as in the middle of `git worktree remove`.
#[test]
fn does_not_answer_for_the_repository_around_a_worktree_that_lost_its_own() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.git(&["worktree", "add", "--quiet", ".trees/x"]);
    let nested = fixture.root().join(".trees/x");
    let repository = Repository::discover(&nested).unwrap();
    fs::remove_file(nested.join(".git")).unwrap();

    let answer = repository.answer(&Query::Overview);

    let Err(GitError::Failed { message, .. }) = answer else {
        panic!("the repository around it was read: {answer:#?}");
    };
    assert!(message.contains("not a git repository"), "{message}");
}

#[test]
fn does_not_open_with_a_git_that_would_ignore_a_protection() {
    let directory = tempfile::tempdir().unwrap();
    write_script(&directory.path().join("git"), "echo 'git version 2.45.0'");
    if !in_environment(
        "does_not_open_with_a_git_that_would_ignore_a_protection",
        &[("PATH", directory.path().as_os_str())],
    ) {
        return;
    }

    let error = Repository::discover("/".as_ref()).err().unwrap();

    assert_eq!(error, GitError::TooOld { found: (2, 45, 0) });
    assert_eq!(
        error.to_string(),
        "git 2.45.0 is too old: hiroen needs 2.45.1 or newer"
    );
}

#[test]
fn lists_every_file_that_differs_from_the_last_commit() {
    let fixture = Fixture::new();
    fixture.write("deleted", "1\n2\n");
    fixture.write("mode.sh", "");
    fixture.write("picture", "\0\x01");
    fixture.write("same", "same\n");
    fixture.write("type", "text\n");
    fixture.write("広縁/名前 前.txt", "1\n2\n3\n4\n5\n");
    fixture.write("広縁/変更.txt", "1\n2\n3\n");
    fixture.commit("始まり");
    fs::remove_file(fixture.root().join("deleted")).unwrap();
    write_script(&fixture.root().join("mode.sh"), "");
    fixture.write("mode.sh", "");
    fixture.write("picture", "\0\x02");
    fs::remove_file(fixture.root().join("type")).unwrap();
    symlink("same", fixture.root().join("type")).unwrap();
    fixture.git(&["mv", "広縁/名前 前.txt", "広縁/名前\n後.txt"]);
    fixture.write("広縁/変更.txt", "1\n二\n3\n4\n");
    fixture.write("added", "new\n");
    fixture.git(&["add", "added"]);
    fixture.write("added", "new\nand more\n");
    fixture.write("-new\tfile", "1\n2");

    assert_eq!(
        overview(&fixture.open()).changes,
        [
            staged(change(ChangeKind::Added, "added", lines(2, 0))),
            change(ChangeKind::Deleted, "deleted", lines(0, 2)),
            change(ChangeKind::Modified, "mode.sh", lines(0, 0)),
            change(ChangeKind::Modified, "picture", Churn::Binary),
            change(ChangeKind::TypeChanged, "type", lines(1, 1)),
            ChangedFile {
                old_path: Some(RepoPath::new("広縁/名前 前.txt")),
                ..staged(change(
                    ChangeKind::Renamed,
                    "広縁/名前\n後.txt",
                    lines(0, 0)
                ))
            },
            change(ChangeKind::Modified, "広縁/変更.txt", lines(2, 1)),
            change(ChangeKind::Untracked, "-new\tfile", lines(2, 0)),
        ]
    );
}

#[test]
fn does_not_list_a_file_whose_content_is_that_of_the_last_commit() {
    let fixture = Fixture::new();
    for path in ["touched", "restored", "deleted-again"] {
        fixture.write(path, "text\n");
        fixture.write(format!("{path}.bin"), "\0");
    }
    fixture.commit("始まり");
    for path in ["restored", "restored.bin", "new"] {
        fixture.write(path, "\0staged");
        fixture.git(&["add", path]);
    }
    fixture.write("restored", "text\n");
    fixture.write("restored.bin", "\0");
    fs::remove_file(fixture.root().join("new")).unwrap();
    for path in ["touched", "touched.bin"] {
        touch(&fixture.root().join(path));
    }

    assert_eq!(overview(&fixture.open()).changes, []);
}

#[test]
fn marks_both_names_as_staged_when_a_renamed_file_no_longer_looks_like_itself() {
    let fixture = Fixture::new();
    fixture.write("old", "1\n2\n3\n");
    fixture.commit("始まり");
    fixture.git(&["mv", "old", "new"]);
    fixture.write("new", "something else\n");

    let overview = overview(&fixture.open());

    assert_eq!(
        overview.changes,
        [
            staged(change(ChangeKind::Added, "new", lines(1, 0))),
            staged(change(ChangeKind::Deleted, "old", lines(0, 3))),
        ]
    );
}

/// Changes the times of a file and nothing else, so that git has to look at its content.
fn touch(path: &Path) {
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[test]
fn lists_a_staged_binary_file_that_changed_again_on_disk() {
    let fixture = Fixture::new();
    fixture.write("bin", "\0one");
    fixture.commit("始まり");
    fixture.write("bin", "\0two");
    fixture.git(&["add", "bin"]);
    fixture.write("bin", "\0three");

    assert_eq!(
        overview(&fixture.open()).changes,
        [staged(change(ChangeKind::Modified, "bin", Churn::Binary))]
    );
}

#[test]
fn says_what_an_untracked_file_is_when_it_does_not_count_its_lines() {
    let fixture = Fixture::new();
    fixture.write("a-binary", "text\0");
    fixture.write("b-empty", "");
    fixture.write("c-largest", vec![b'\n'; 1 << 20]);
    fixture.write("d-larger", vec![b'\n'; (1 << 20) + 1]);
    symlink("/dev/zero", fixture.root().join("e-link")).unwrap();
    fixture.git(&["init", "--quiet", "f-nested"]);
    fixture.write("g-secret", "");
    fs::set_permissions(
        fixture.root().join("g-secret"),
        std::os::unix::fs::PermissionsExt::from_mode(0o000),
    )
    .unwrap();

    let changes = overview(&fixture.open()).changes;

    let untracked = |path, churn| change(ChangeKind::Untracked, path, churn);
    assert_eq!(
        changes,
        [
            untracked("a-binary", Churn::Binary),
            untracked("b-empty", lines(0, 0)),
            untracked("c-largest", lines(1 << 20, 0)),
            untracked(
                "d-larger",
                Churn::Large {
                    bytes: (1 << 20) + 1
                }
            ),
            untracked("e-link", lines(1, 0)),
            untracked("f-nested/", Churn::NestedRepository),
            untracked(
                "g-secret",
                Churn::Unreadable("Permission denied (os error 13)".to_owned())
            ),
        ]
    );
}

#[test]
fn marks_a_file_with_a_conflict_as_unmerged() {
    let fixture = Fixture::new();
    fixture.write("f", "base\n");
    fixture.commit("base");
    fixture.git(&["switch", "--quiet", "--create", "other"]);
    fixture.write("f", "other\n");
    fixture.commit("other");
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.write("f", "main\n");
    fixture.commit("main");
    let merge = fixture.git_in(&fixture.root(), &["merge", "other"]);
    assert!(!merge.status.success());

    let repository = fixture.open();
    assert_eq!(
        overview(&repository).changes,
        [change(ChangeKind::Unmerged, "f", lines(4, 0))]
    );

    fixture.write("f", "main\n");
    assert_eq!(
        overview(&repository).changes,
        [change(ChangeKind::Unmerged, "f", lines(0, 0))],
        "the conflict is still open when the file looks like the last commit"
    );
}

#[test]
fn shows_a_repository_without_a_commit() {
    for format in ["sha1", "sha256"] {
        let fixture = Fixture::with_object_format(format);
        fixture.write("staged", "1\n");
        fixture.git(&["add", "staged"]);
        fixture.write("untracked", "1\n2\n");

        assert_eq!(
            overview(&fixture.open()),
            Overview {
                work_tree: fixture.root(),
                head: Head::Branch {
                    name: "main".to_owned(),
                    upstream: None
                },
                changes: vec![
                    staged(change(ChangeKind::Added, "staged", lines(1, 0))),
                    change(ChangeKind::Untracked, "untracked", lines(2, 0)),
                ],
                commit_total: 0,
                recent: vec![],
                branches: vec![],
                worktrees: vec![Worktree {
                    path: fixture.root(),
                    branch: Some("main".to_owned()),
                    current: true,
                    state: WorktreeState::Ready {
                        changes: 2,
                        divergence: None,
                        time: None
                    },
                }],
            }
        );
    }
}

#[test]
fn shows_the_newest_commits_with_their_refs() {
    let fixture = Fixture::new();
    let first = fixture.commit("始まり");
    fixture.git(&["tag", "--annotate", "v1", "--message", "一"]);
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    let side = fixture.commit("side");
    fixture.git(&["switch", "--quiet", "main"]);
    let main = fixture.commit("two\nline subject\n\nbody");
    fixture.git(&["merge", "--quiet", "side", "--message", "合流 \x01 : * |"]);
    let merge = fixture.sha("HEAD");
    fixture.git(&["update-ref", "refs/remotes/origin/main", main.as_str()]);
    fixture.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    let commit =
        |sha: &Sha, hours: i64, parents: &[&Sha], refs: &[RefLabel], subject: &str| Commit {
            sha: sha.clone(),
            short: sha.as_str()[..7].to_owned(),
            parents: parents.iter().copied().cloned().collect(),
            author: "庭師".to_owned(),
            time: FIRST_COMMIT + hours * HOUR,
            refs: refs.to_vec(),
            subject: subject.to_owned(),
            body: String::new(),
        };

    let overview = overview(&fixture.open());

    assert_eq!(overview.commit_total, 4);
    assert_eq!(
        overview.recent,
        [
            commit(
                &merge,
                3,
                &[&main, &side],
                &[RefLabel::Local("main".to_owned())],
                "合流 \x01 : * |"
            ),
            Commit {
                body: "body".to_owned(),
                ..commit(
                    &main,
                    2,
                    &[&first],
                    &[RefLabel::Remote("origin/main".to_owned())],
                    "two line subject"
                )
            },
            commit(
                &side,
                1,
                &[&first],
                &[RefLabel::Local("side".to_owned())],
                "side"
            ),
            commit(&first, 0, &[], &[RefLabel::Tag("v1".to_owned())], "始まり"),
        ]
    );
}

#[test]
fn shows_only_the_most_recent_commits_but_counts_all() {
    let fixture = Fixture::new();
    for number in 0..RECENT_COMMITS + 2 {
        fixture.commit(&number.to_string());
    }

    let overview = overview(&fixture.open());

    assert_eq!(overview.commit_total, RECENT_COMMITS + 2);
    assert_eq!(overview.recent.len(), RECENT_COMMITS);
    assert_eq!(overview.recent[0].subject, "9");
}

#[test]
fn shows_as_many_commits_as_it_was_told_and_no_more_than_there_are() {
    let fixture = Fixture::new();
    for subject in ["one", "two", "three"] {
        fixture.commit(subject);
    }

    for (told, expected) in [
        (1, &["three"][..]),
        (2, &["three", "two"]),
        (100, &["three", "two", "one"]),
    ] {
        let overview = overview(&fixture.open().with_recent_commits(told));
        assert_eq!(subjects(&overview.recent), expected, "{told}");
        assert_eq!(overview.commit_total, 3);
    }
}

/// Its name is the short SHA of the first commit in the list.
#[test]
fn names_a_detached_head_although_it_shows_a_single_commit() {
    let fixture = Fixture::new();
    fixture.commit("one");
    let head = fixture.commit("two");
    fixture.git(&["switch", "--quiet", "--detach"]);

    let overview = overview(&fixture.open().with_recent_commits(1));

    let short = head.as_str()[..7].to_owned();
    assert_eq!(overview.head, Head::Detached { short });
    assert_eq!(subjects(&overview.recent), ["two"]);
}

#[test]
fn says_which_branch_is_checked_out_and_how_far_it_is_from_its_upstream() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.git(&["remote", "add", "origin", "."]);
    fixture.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    fixture.commit("two");
    let head = |name: &str, upstream| Head::Branch {
        name: name.to_owned(),
        upstream,
    };
    let repository = fixture.open();
    assert_eq!(overview(&repository).head, head("main", None));

    fixture.git(&["branch", "--quiet", "--set-upstream-to=origin/main"]);
    assert_eq!(
        overview(&repository).head,
        head(
            "main",
            Some(Divergence {
                ahead: 1,
                behind: 0
            })
        )
    );

    fixture.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    assert_eq!(overview(&repository).head, head("main", None));

    fixture.git(&["switch", "--quiet", "--detach"]);
    assert_eq!(
        overview(&repository).head,
        Head::Detached {
            short: fixture.sha("HEAD").as_str()[..7].to_owned()
        }
    );
}

#[test]
fn says_where_every_branch_stands_against_the_base() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.git(&["branch", "merged"]);
    fixture.git(&["switch", "--quiet", "--create", "機能/一覧"]);
    let ahead = fixture.commit("一");
    fixture.commit("二");
    fixture.git(&["branch", "older", ahead.as_str()]);
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.commit("main");
    fixture.git(&["switch", "--quiet", "merged"]);

    let branches = overview(&fixture.open()).branches;

    let expected = |name: &str, hours: i64, subject: &str, standing| Branch {
        name: name.to_owned(),
        tip: fixture.sha(&format!("refs/heads/{name}")),
        time: FIRST_COMMIT + hours * HOUR,
        subject: subject.to_owned(),
        current: name == "merged",
        standing,
    };
    let diverged = |ahead, behind| Standing::Diverged(Divergence { ahead, behind });
    assert_eq!(
        branches,
        [
            expected("merged", 0, "始まり", Standing::Merged),
            expected("main", 3, "main", Standing::Base),
            expected("機能/一覧", 2, "二", diverged(2, 1)),
            expected("older", 1, "一", diverged(1, 1)),
        ]
    );
}

/// The name of the branch that counts as the base, seen from where the branches stand.
fn standings(repository: &Repository) -> Vec<(String, Standing)> {
    overview(repository)
        .branches
        .into_iter()
        .map(|branch| (branch.name, branch.standing))
        .collect()
}

#[test]
fn takes_the_default_branch_of_origin_as_the_base_before_main_and_master() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.git(&["switch", "--quiet", "--create", "work"]);
    fixture.git(&["branch", "--delete", "main"]);
    let repository = fixture.open();
    let work = |standing| [("work".to_owned(), standing)];
    assert_eq!(standings(&repository), work(Standing::NoBase));

    fixture.git(&["update-ref", "refs/remotes/origin/master", "HEAD"]);
    fixture.commit("one");
    let ahead = |ahead| Standing::Diverged(Divergence { ahead, behind: 0 });
    assert_eq!(standings(&repository), work(ahead(1)));

    fixture.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    fixture.commit("two");
    fixture.git(&["update-ref", "refs/heads/master", "HEAD^"]);
    fixture.commit("three");
    assert_eq!(
        standings(&repository),
        [
            ("work".to_owned(), ahead(2)),
            ("master".to_owned(), Standing::Merged)
        ],
        "origin/main comes before a local master"
    );

    fixture.git(&["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    fixture.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/trunk",
    ]);
    assert_eq!(standings(&repository)[0].1, Standing::Merged);

    fixture.git(&["branch", "trunk", "HEAD^"]);
    assert_eq!(
        standings(&repository),
        [
            ("work".to_owned(), ahead(1)),
            ("trunk".to_owned(), Standing::Base),
            ("master".to_owned(), Standing::Merged),
        ],
        "the local branch comes before the remote one of the same name"
    );
}

#[test]
fn shows_the_state_of_every_worktree() {
    let fixture = Fixture::new();
    fixture.write("file", "1\n");
    let first = fixture.commit("始まり");
    for (name, options) in [
        ("作業 木", ["-b", "作業"]),
        ("detached", ["--detach", "--quiet"]),
        ("missing", ["-b", "gone"]),
        ("broken", ["-b", "broken"]),
    ] {
        fixture.git(
            &[
                &["worktree", "add", "--quiet"][..],
                &options,
                &[&format!("../{name}")],
            ]
            .concat(),
        );
    }
    let beside = |name: &str| fixture.outside().join(name);
    fs::write(beside("作業 木").join("file"), "2\n").unwrap();
    fs::write(beside("作業 木").join("new"), "").unwrap();
    for name in ["作業 木", "detached"] {
        assert!(
            fixture
                .git_in(
                    &beside(name),
                    &["commit", "--quiet", "--allow-empty", "--message", name]
                )
                .status
                .success()
        );
    }
    fs::remove_dir_all(beside("missing")).unwrap();
    fs::write(
        fixture.root().join(".git/worktrees/broken/index"),
        "not an index",
    )
    .unwrap();
    let main = fixture.commit("main");
    assert_ne!(first, main);

    let opened_in_the_middle = Repository::discover(&beside("detached")).unwrap();
    let worktrees = overview(&opened_in_the_middle).worktrees;

    let ready = |changes, hours: i64, (ahead, behind)| WorktreeState::Ready {
        changes,
        divergence: Some(Divergence { ahead, behind }),
        time: Some(FIRST_COMMIT + hours * HOUR),
    };
    let expected = |name: &str, branch: Option<&str>, state| Worktree {
        path: beside(name),
        branch: branch.map(str::to_owned),
        current: name == "detached",
        state,
    };
    let WorktreeState::Failed(reason) = &worktrees[2].state else {
        panic!("{worktrees:?}");
    };
    assert!(reason.contains("index"), "{reason}");
    assert_eq!(
        worktrees,
        [
            expected("detached", None, ready(0, 2, (1, 1))),
            expected("repo", Some("main"), ready(0, 3, (0, 0))),
            expected(
                "broken",
                Some("broken"),
                WorktreeState::Failed(reason.clone())
            ),
            expected("missing", Some("gone"), WorktreeState::Missing),
            expected("作業 木", Some("作業"), ready(2, 1, (1, 1))),
        ]
    );
}

#[test]
fn finds_its_own_worktree_when_the_git_directory_lies_elsewhere() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.git(&["init", "--quiet", "--separate-git-dir=../elsewhere"]);
    fixture.write("new", "");

    let worktrees = overview(&fixture.open()).worktrees;

    assert_eq!(
        worktrees,
        [Worktree {
            path: fixture.root(),
            branch: Some("main".to_owned()),
            current: true,
            state: WorktreeState::Ready {
                changes: 1,
                divergence: Some(Divergence {
                    ahead: 0,
                    behind: 0
                }),
                time: Some(FIRST_COMMIT),
            },
        }]
    );
}

#[test]
fn does_not_list_a_bare_repository_as_a_worktree() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.git(&["clone", "--quiet", "--bare", ".", "../bare.git"]);
    let tree = fixture.outside().join("tree");
    let added = fixture.git_in(
        &fixture.outside().join("bare.git"),
        &["worktree", "add", "--quiet", "../tree", "main"],
    );
    assert!(added.status.success());

    let worktrees = overview(&Repository::discover(&tree).unwrap()).worktrees;

    assert_eq!(worktrees.len(), 1);
    assert_eq!(worktrees[0].path, tree);
    assert!(worktrees[0].current);
}

/// Takes an object away from git and returns where it was and where it is now.
fn hide_object(fixture: &Fixture, object: &Sha) -> (PathBuf, PathBuf) {
    let (directory, file) = object.as_str().split_at(2);
    let place = Path::new(".git/objects").join(directory).join(file);
    let (place, aside) = (fixture.root().join(place), fixture.outside().join("aside"));
    fs::rename(&place, &aside).unwrap();
    (place, aside)
}

#[test]
fn reads_the_history_again_only_after_a_ref_has_moved() {
    let fixture = Fixture::new();
    let first = fixture.commit("始まり");
    fixture.commit("two");
    fixture.commit("three");
    let repository = fixture.open();
    let before = overview(&repository);

    // Without its first commit, git cannot walk the history to the end.
    let (place, aside) = hide_object(&fixture, &first);
    let log = fixture.git_in(&fixture.root(), &["log"]);
    assert!(!log.status.success(), "the walk must be impossible");

    fixture.write("new", "");
    let after = overview(&repository);
    assert_eq!(after.changes.len(), 1);
    assert_eq!(after.recent, before.recent);
    assert_eq!(after.commit_total, 3);

    fixture.commit("four");
    let Err(GitError::Failed { .. }) = repository.answer(&Query::Overview) else {
        panic!("the history was not read after a commit");
    };

    fs::rename(&aside, &place).unwrap();
    let after = overview(&repository);
    assert_eq!(after.commit_total, 4);
    assert_eq!(after.recent[0].subject, "four");
}

#[test]
fn follows_a_detached_worktree_although_no_ref_moves_with_it() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.git(&["worktree", "add", "--quiet", "--detach", "../detached"]);
    let repository = fixture.open();
    let state = || overview(&repository).worktrees[1].state.clone();
    let ready = |hours: i64, ahead| WorktreeState::Ready {
        changes: 0,
        divergence: Some(Divergence { ahead, behind: 0 }),
        time: Some(FIRST_COMMIT + hours * HOUR),
    };
    assert_eq!(state(), ready(0, 0));

    let detached = fixture.outside().join("detached");
    fixture.git_in(
        &detached,
        &["commit", "--quiet", "--allow-empty", "--message", "two"],
    );

    assert_eq!(state(), ready(1, 1));
}

#[test]
fn lists_the_whole_history_of_head() {
    let fixture = Fixture::new();
    let repository = fixture.open();
    assert_eq!(history(&repository), []);

    for number in 0..RECENT_COMMITS + 2 {
        fixture.commit(&number.to_string());
    }
    fixture.git(&["tag", "first", "HEAD~9"]);
    fixture.git(&["switch", "--quiet", "--create", "elsewhere"]);
    fixture.commit("elsewhere");
    fixture.git(&["switch", "--quiet", "main"]);

    let commits = history(&repository);
    assert_eq!(
        subjects(&commits),
        ["9", "8", "7", "6", "5", "4", "3", "2", "1", "0"]
    );
    assert_eq!(commits[9].refs, [RefLabel::Tag("first".to_owned())]);
    assert_eq!(commits[0].parents, [commits[1].sha.clone()]);
}

/// Adds a file whose name is not UTF-8 to the index alone, because macOS refuses it on disk.
/// `content` names an object, such as `HEAD:file`.
fn track_a_name_that_is_not_utf8(fixture: &Fixture, name: &[u8], content: &str) -> RepoPath {
    let name = OsString::from_vec(name.to_vec());
    let blob = fixture.git(&["rev-parse", content]);
    let mut entry = OsString::from(format!("100644,{},", blob.trim_end()));
    entry.push(&name);
    fixture.git(&[
        "update-index".as_ref(),
        "--add".as_ref(),
        "--cacheinfo".as_ref(),
        entry.as_os_str(),
    ]);
    RepoPath::new(name)
}

#[test]
fn lists_every_tracked_file_once_and_every_commit_with_its_body() {
    let fixture = Fixture::new();
    fixture.write("conflict", "base\n");
    fixture.write("縁側/障子.txt", "一\n");
    fixture.commit("始まり\n\n本文の一行目\n\n二つ目の段落");
    fixture.git(&["switch", "--quiet", "--create", "other"]);
    fixture.write("conflict", "other\n");
    fixture.commit("other");
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.write("conflict", "main\n");
    fixture.commit("main");
    let merge = fixture.git_in(&fixture.root(), &["merge", "other"]);
    assert!(!merge.status.success());
    let not_utf8 = track_a_name_that_is_not_utf8(&fixture, b"caf\xe9", "HEAD:conflict");
    fixture.write("untracked", "");
    let repository = fixture.open();

    let contents = contents(&repository);

    assert_eq!(
        contents.tracked,
        [
            not_utf8,
            RepoPath::new("conflict"),
            RepoPath::new("縁側/障子.txt")
        ],
        "a conflict has three entries in the index"
    );
    assert_eq!(subjects(&contents.commits), ["main", "始まり"]);
    assert_eq!(contents.commits[1].body, "本文の一行目\n\n二つ目の段落");
    assert_eq!(contents.commits, history(&repository), "refs included");
}

/// The commits of a file, asked by the name it has on disk and in the last commit.
fn file_history(repository: &Repository, path: &str) -> Vec<FileCommit> {
    let query = Query::File {
        path: RepoPath::new(path),
        committed_as: RepoPath::new(path),
    };
    match repository.answer(&query).unwrap() {
        Answer::File(commits) => commits,
        other => panic!("{other:?}"),
    }
}

/// Each commit of a file by its subject, with the name of the file there and the one before it.
fn names(commits: &[FileCommit]) -> Vec<(&str, String, Option<String>)> {
    let name = |found: &FileCommit| {
        let old_path = found.old_path.as_ref().map(RepoPath::display);
        (found.path.display(), old_path)
    };
    commits
        .iter()
        .map(|found| (found, name(found)))
        .map(|(found, (path, old_path))| (found.commit.subject.as_str(), path, old_path))
        .collect()
}

#[test]
fn follows_a_file_past_its_renames_and_names_it_as_each_commit_does() {
    let fixture = Fixture::new();
    fixture.write("初め.txt", "1\n2\n3\n4\n5\n6\n7\n8\n");
    fixture.write("other", "other\n");
    fixture.commit("始まり\n\nbody");
    fs::create_dir(fixture.root().join("部屋")).unwrap();
    fixture.git(&["mv", "初め.txt", "部屋/二.txt"]);
    fixture.commit("move");
    fixture.write("部屋/二.txt", "1\n2\n3\n4\n5\n6\n7\neight\n");
    fixture.commit("edit");
    fixture.write("other", "changed\n");
    fixture.commit("elsewhere");
    fixture.git(&["mv", "部屋/二.txt", "三.txt"]);
    fixture.write("三.txt", "one\n2\n3\n4\n5\n6\n7\neight\n");
    fixture.commit("move and edit");
    fixture.write("三.txt", "one\n2\n3\n4\n5\n6\n7\neight\nnine\n");
    fixture.commit("last");
    let repository = fixture.open();

    let commits = file_history(&repository, "三.txt");

    let name = |name: &str| name.to_owned();
    assert_eq!(
        names(&commits),
        [
            ("last", name("三.txt"), None),
            ("move and edit", name("三.txt"), Some(name("部屋/二.txt"))),
            ("edit", name("部屋/二.txt"), None),
            ("move", name("部屋/二.txt"), Some(name("初め.txt"))),
            ("始まり", name("初め.txt"), None),
        ]
    );
    let whole = history(&repository);
    assert_eq!(commits[0].commit, whole[0], "refs included");
    assert_eq!(commits[4].commit, whole[5], "the body included");
}

/// The names of the commits that are in the history of a file.
fn file_subjects(repository: &Repository, path: &str) -> Vec<String> {
    let commits = file_history(repository, path);
    let subjects = commits.into_iter().map(|found| found.commit.subject);
    subjects.collect()
}

/// Each name would also stand for the file `ab.txt`, or for an option, if git took it for more than
/// a name.
#[test]
fn the_name_of_a_file_is_taken_as_it_is() {
    let fixture = Fixture::new();
    fixture.write("ab.txt", "ab\n");
    fixture.commit("ab");
    let special = [
        "[ab]*.txt",
        "*",
        "--all",
        ":(top)ab.txt",
        "縁側/障子 の\n紙.txt",
    ];
    for name in special {
        fixture.write(name, name);
        fixture.commit(&format!("add {name:?}"));
    }
    let repository = fixture.open();
    for name in special {
        assert_eq!(file_subjects(&repository, name), [format!("add {name:?}")]);
    }
}

#[test]
fn a_file_without_a_commit_has_no_history_and_one_that_came_back_has_all_of_it() {
    let fixture = Fixture::new();
    fixture.write("new", "1\n");
    let repository = fixture.open();
    assert_eq!(file_history(&repository, "new"), []);
    assert_eq!(
        contents(&repository),
        Contents {
            tracked: vec![],
            commits: vec![]
        },
        "before the first commit"
    );
    fixture.write("f", "1\n");
    fixture.git(&["add", "f"]);
    fixture.git(&["commit", "--quiet", "--message", "始まり"]);
    assert_eq!(file_history(&repository, "new"), []);

    fs::remove_file(fixture.root().join("f")).unwrap();
    fixture.git(&["commit", "--quiet", "--all", "--message", "remove"]);
    fixture.write("f", "again\n");
    fixture.git(&["add", "f"]);
    fixture.git(&["commit", "--quiet", "--message", "again"]);
    assert_eq!(
        file_subjects(&repository, "f"),
        ["again", "remove", "始まり"]
    );
}

#[test]
fn a_merge_is_in_the_history_of_a_file_only_if_it_made_the_file_what_it_is() {
    let fixture = Fixture::new();
    fixture.write("f", "base\n");
    fixture.commit("base");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    fixture.write("f", "side\n");
    fixture.commit("side");
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.write("f", "main\n");
    fixture.commit("main");
    let merge = fixture.git_in(&fixture.root(), &["merge", "side"]);
    assert!(!merge.status.success());
    fixture.write("f", "both\n");
    fixture.commit("conflict");
    fixture.git(&["switch", "--quiet", "--create", "clean", "HEAD^"]);
    fixture.write("elsewhere", "");
    fixture.commit("elsewhere");
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.git(&["merge", "--quiet", "clean", "--message", "clean"]);
    let repository = fixture.open();

    assert_eq!(history(&repository)[0].subject, "clean");
    assert_eq!(
        file_subjects(&repository, "f"),
        ["conflict", "main", "side", "base"]
    );
}

/// git takes any file for the source of a new one, and every empty file for a copy of the others.
#[test]
fn the_history_of_a_file_does_not_go_on_into_the_file_it_was_copied_from() {
    let fixture = Fixture::new();
    fixture.write("original", "1\n2\n3\n4\n5\n");
    fixture.write("empty", "");
    fixture.commit("始まり");
    fixture.write("original", "1\n2\n3\n4\n5\n6\n");
    fixture.commit("edit the original");
    fixture.write("copy", "1\n2\n3\n4\n5\n6\n");
    fixture.write("also empty", "");
    fixture.commit("copy");
    fixture.write("copy", "one\n2\n3\n4\n5\n6\n");
    fixture.commit("edit the copy");
    let repository = fixture.open();

    let name = |name: &str| name.to_owned();
    assert_eq!(
        names(&file_history(&repository, "copy")),
        [
            ("edit the copy", name("copy"), None),
            ("copy", name("copy"), None),
        ]
    );
    assert_eq!(
        names(&file_history(&repository, "also empty")),
        [("copy", name("also empty"), None)]
    );
}

#[test]
fn the_first_commit_is_in_the_history_of_a_file_although_the_configuration_hides_its_files() {
    let fixture = Fixture::new();
    fixture.git(&["config", "log.showRoot", "false"]);
    fixture.write("f", "1\n");
    fixture.commit("始まり");
    assert_eq!(file_subjects(&fixture.open(), "f"), ["始まり"]);
}

/// git 2.56 lists the edit, and before the rename because it is newer. An older git leaves it out.
#[test]
fn an_edit_that_git_finds_beside_a_rename_has_the_old_name() {
    let fixture = Fixture::new();
    let numbers = |first, last| format!("{first}\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n{last}\n");
    fixture.write("old", numbers("1", "12"));
    fixture.commit("始まり");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    fixture.git(&["mv", "old", "new"]);
    fixture.write("new", numbers("one", "12"));
    fixture.commit("rename");
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.write("old", numbers("1", "twelve"));
    fixture.commit("beside it");
    fixture.git(&["merge", "--quiet", "side", "--message", "merge"]);
    fixture.write("new", numbers("one", "zwölf"));
    fixture.commit("after");
    let repository = fixture.open();

    let commits = file_history(&repository, "new");

    let name = |name: &str| name.to_owned();
    let mut expected = vec![
        ("after", name("new"), None),
        ("beside it", name("old"), None),
        ("rename", name("new"), Some(name("old"))),
        ("始まり", name("old"), None),
    ];
    let known_to_git = fixture.git(&["log", "--follow", "--format=%s", "new"]);
    expected.retain(|(subject, ..)| known_to_git.lines().any(|known| known == *subject));
    assert_eq!(names(&commits), expected);
}

/// Every commit here changes another file too. The merge is compared with its first parent.
#[test]
fn a_commit_in_the_history_of_a_file_shows_what_it_did_to_that_file_only() {
    let fixture = Fixture::new();
    let commit = |name: &str, first: &str, subject: &str| {
        fixture.write(name, format!("{first}\n2\n3\n4\n5\n"));
        fixture.write("other", subject);
        fixture.commit(subject);
    };
    commit("old", "1", "始まり");
    commit("old", "one", "edit");
    fixture.git(&["mv", "old", "new"]);
    commit("new", "eins", "rename");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    commit("new", "side", "side");
    fixture.git(&["switch", "--quiet", "main"]);
    commit("new", "main", "main");
    let merge = fixture.git_in(&fixture.root(), &["merge", "side"]);
    assert!(!merge.status.success());
    commit("new", "both", "merge");
    let repository = fixture.open();

    let patches: Vec<_> = file_history(&repository, "new")
        .iter()
        .map(|found| {
            let target = DiffTarget {
                path: found.path.clone(),
                old_path: found.old_path.clone(),
                range: DiffRange::Commit(found.commit.sha.clone()),
            };
            let Ok(Answer::Diff(patch)) = repository.answer(&Query::Diff(target)) else {
                panic!("no patch");
            };
            let lines = written(&patch);
            let changed = lines.iter().filter(|line| !line.starts_with(' '));
            (found.commit.subject.clone(), changed.cloned().collect())
        })
        .collect();

    let expected: [(&str, &[&str]); 6] = [
        ("merge", &["-main", "+both"]),
        ("main", &["-eins", "+main"]),
        ("side", &["-eins", "+side"]),
        ("rename", &["-one", "+eins"]),
        ("edit", &["-1", "+one"]),
        ("始まり", &["+1", "+2", "+3", "+4", "+5"]),
    ];
    let own = |lines: &[&str]| lines.iter().map(|line| (*line).to_owned()).collect();
    let expected = expected.map(|(subject, lines)| (subject.to_owned(), own(lines)));
    assert_eq!(patches, expected as [(String, Vec<String>); 6]);
}

/// The page keeps the names it was opened with and asks again on every refresh.
#[test]
fn a_rename_can_be_committed_while_the_history_of_the_file_is_open() {
    let fixture = Fixture::new();
    fixture.write("old", "1\n2\n3\n4\n5\n");
    fixture.commit("始まり");
    fixture.write("new", "another file\n");
    fixture.commit("another file");
    fixture.git(&["rm", "--quiet", "new"]);
    fixture.commit("it goes");
    fixture.git(&["mv", "old", "new"]);
    let repository = fixture.open();
    let query = Query::File {
        path: RepoPath::new("new"),
        committed_as: RepoPath::new("old"),
    };
    let name = |name: &str| name.to_owned();

    let Ok(Answer::File(before)) = repository.answer(&query) else {
        panic!("no history");
    };
    assert_eq!(names(&before), [("始まり", name("old"), None)]);

    fixture.commit("rename");
    let Ok(Answer::File(after)) = repository.answer(&query) else {
        panic!("no history");
    };
    assert_eq!(
        names(&after),
        [
            ("rename", name("new"), Some(name("old"))),
            ("始まり", name("old"), None),
        ]
    );
}

/// The name then stands for every file of the folder, and git lists the commits of all of them.
#[test]
fn a_file_with_the_name_of_a_former_folder_has_only_its_own_commits() {
    let fixture = Fixture::new();
    fixture.write("bin/tool", "1\n2\n3\n4\n5\n6\n7\n8\n");
    fixture.write("bin/other", "other\n");
    fixture.commit("始まり");
    fixture.write("bin/other", "changed\n");
    fixture.commit("only the other file");
    fixture.write("bin/tool", "1\n2\n3\n4\n5\n6\n7\neight\n");
    fixture.commit("the tool");
    fs::remove_dir_all(fixture.root().join("bin")).unwrap();
    fixture.write("bin", "1\n2\n3\n4\n5\n6\n7\neight\nnine\n");
    fixture.commit("one file is enough");
    let repository = fixture.open();

    let name = |name: &str| name.to_owned();
    assert_eq!(
        names(&file_history(&repository, "bin")),
        [
            ("one file is enough", name("bin"), Some(name("bin/tool"))),
            ("the tool", name("bin/tool"), None),
            ("始まり", name("bin/tool"), None),
        ]
    );
}

/// The functions of a file, asked by the name it has on disk and in the last commit.
fn functions(repository: &Repository, path: &str) -> Vec<SeenFunction> {
    functions_of(repository, path, path)
}

fn functions_of(repository: &Repository, path: &str, committed_as: &str) -> Vec<SeenFunction> {
    let query = Query::Functions {
        path: RepoPath::new(path),
        committed_as: RepoPath::new(committed_as),
    };
    match repository.answer(&query).unwrap() {
        Answer::Functions(functions) => functions,
        other => panic!("{other:?}"),
    }
}

/// Each function by its name, with its lines.
fn outline(functions: &[SeenFunction]) -> Vec<(&str, RangeInclusive<u32>)> {
    functions
        .iter()
        .map(|seen| (seen.function.name.as_str(), seen.function.lines.clone()))
        .collect()
}

#[test]
fn lists_the_functions_of_the_last_commit_and_not_of_the_disk() {
    let fixture = Fixture::new();
    fixture.write(
        "src/庭.rs",
        "fn sweep() {\n    1;\n}\n\nfn rake() {\n    1;\n}\n",
    );
    fixture.commit("始まり");
    fixture.write("src/庭.rs", "\n\nfn only_on_disk() {\n}\n");
    fixture.git(&["add", "src/庭.rs"]);

    let functions = functions(&fixture.open(), "src/庭.rs");

    assert_eq!(outline(&functions), [("sweep", 1..=3), ("rake", 5..=7)]);
    let version = fixture.sha("HEAD:src/庭.rs");
    assert!(functions.iter().all(|seen| seen.version == version));
}

/// Whatever is not an ordinary file is left out by what it is, and not because no function is in it.
#[test]
fn finds_no_function_where_the_last_commit_has_no_file_or_no_function() {
    const FUNCTION: &str = "fn sweep() {}\n";
    let fixture = Fixture::new();
    fixture.write("untracked.rs", FUNCTION);
    let repository = fixture.open();
    assert_eq!(functions(&repository, "untracked.rs"), []);

    fixture.write("tracked.rs", FUNCTION);
    fixture.write("folder.rs/inside.rs", FUNCTION);
    fixture.write("empty.rs", "");
    fixture.write("without.rs", "// 庭\n");
    symlink(FUNCTION, fixture.root().join("link.rs")).unwrap();
    fixture.git(&["add", "--all"]);
    fixture.git(&["rm", "--quiet", "--cached", "untracked.rs"]);
    let module = format!("160000,{},module.rs", "1".repeat(40));
    fixture.git(&["update-index", "--add", "--cacheinfo", &module]);
    fixture.git(&["commit", "--quiet", "--message", "始まり"]);

    for name in [
        "untracked.rs",
        "folder.rs",
        "folder.rs/",
        "empty.rs",
        "without.rs",
        "link.rs",
        "module.rs",
    ] {
        assert_eq!(functions(&repository, name), [], "{name}");
    }
    assert_eq!(
        outline(&functions(&repository, "tracked.rs")),
        [("sweep", 1..=1)]
    );
}

#[test]
fn says_that_git_could_not_read_the_file_with_the_functions() {
    let fixture = Fixture::new();
    fixture.write("garden.rs", "fn sweep() {}\n");
    fixture.commit("始まり");
    let (place, aside) = hide_object(&fixture, &fixture.sha("HEAD:garden.rs"));
    let repository = fixture.open();
    let query = Query::Functions {
        path: RepoPath::new("garden.rs"),
        committed_as: RepoPath::new("garden.rs"),
    };

    let answer = repository.answer(&query);

    let Err(GitError::Failed { command, .. }) = answer else {
        panic!("a file that is not there was read: {answer:#?}");
    };
    assert_eq!(command, "cat-file");
    fs::rename(&aside, &place).unwrap();
    assert_eq!(
        functions(&repository, "garden.rs").len(),
        1,
        "the failure is not kept"
    );
}

/// A version that was read before is not read again, so its content can be gone.
#[test]
fn finds_the_functions_again_only_after_the_file_has_changed() {
    let fixture = Fixture::new();
    fixture.write("garden.rs", "fn sweep() {}\n");
    fixture.commit("始まり");
    let repository = fixture.open();
    let before = functions(&repository, "garden.rs");

    fixture.commit("nothing");
    hide_object(&fixture, &before[0].version);
    assert_eq!(functions(&repository, "garden.rs"), before);

    fixture.write("garden.rs", "\nfn sweep() {}\n");
    fixture.commit("change");
    assert_eq!(
        outline(&functions(&repository, "garden.rs")),
        [("sweep", 2..=2)]
    );
}

/// The page keeps the names it was opened with and asks again on every refresh.
#[test]
fn finds_the_functions_of_a_file_before_and_after_its_rename_is_committed() {
    let fixture = Fixture::new();
    fixture.write("old.rs", "fn sweep() {}\n");
    fixture.commit("始まり");
    fixture.git(&["mv", "old.rs", "new.rs"]);
    let repository = fixture.open();
    let functions = || functions_of(&repository, "new.rs", "old.rs");
    assert_eq!(outline(&functions()), [("sweep", 1..=1)]);

    fixture.commit("rename");
    assert_eq!(outline(&functions()), [("sweep", 1..=1)]);

    fixture.write("old.rs", "fn another_file() {}\n");
    fixture.commit("the old name is free");
    assert_eq!(outline(&functions()), [("sweep", 1..=1)]);
}

/// Each name would also stand for the file `ab.rs`, for an option or for the end of a range, if git
/// took it for more than a name.
const SPECIAL_NAMES: [&str; 8] = [
    "[ab]*.rs",
    "*.rs",
    "-L1,1:ab.rs",
    "--all.rs",
    ":(top)ab.rs",
    ":ab.rs",
    "縁側/障子 の\n\"紙\".rs",
    "ab.rs:1,2.rs",
];

#[test]
fn a_function_is_that_of_the_file_with_exactly_this_name() {
    const NOT_UTF8: &[u8] = b"caf\xe9.rs";
    let content = |line: &str| format!("\nfn sweep() {{\n    {line};\n}}\n");
    let fixture = Fixture::new();
    fixture.write("ab.rs", "fn decoy() {}\n");
    fixture.write("one", content("1"));
    fixture.write("two", content("2"));
    for name in SPECIAL_NAMES {
        fixture.write(name, content("1"));
    }
    fixture.commit("始まり");
    // After the other commits, which take what is on disk.
    let mut names = SPECIAL_NAMES.map(RepoPath::new).to_vec();
    for name in SPECIAL_NAMES {
        fixture.write(name, content("2"));
        fixture.commit(&format!("change {name:?}"));
    }
    names.push(track_a_name_that_is_not_utf8(
        &fixture, NOT_UTF8, "HEAD:one",
    ));
    fixture.git(&["commit", "--quiet", "--message", "始まり"]);
    let not_utf8 = track_a_name_that_is_not_utf8(&fixture, NOT_UTF8, "HEAD:two");
    let subject = format!("change {:?}", not_utf8.as_os_str());
    fixture.git(&["commit", "--quiet", "--message", &subject]);
    let repository = fixture.open();

    for name in &names {
        let (path, committed_as) = (name.clone(), name.clone());
        let query = Query::Functions { path, committed_as };
        let Ok(Answer::Functions(functions)) = repository.answer(&query) else {
            panic!("no functions of {name:?}");
        };
        assert_eq!(outline(&functions), [("sweep", 2..=4)], "{name:?}");

        let query = Query::Function {
            path: name.clone(),
            committed_as: name.clone(),
            seen: functions[0].clone(),
        };
        let Ok(Answer::Function(detail)) = repository.answer(&query) else {
            panic!("no history of the function in {name:?}");
        };
        let change = format!("change {:?}", name.as_os_str());
        assert_eq!(function_subjects(&detail), [&change, "始まり"]);

        let patch = function_diff(&repository, &detail, 0).unwrap();
        assert_eq!(
            written(&patch),
            [" fn sweep() {", "-    1;", "+    2;", " }"],
            "{name:?}"
        );
    }
}

/// The text of functions, each with the lines of its body. An empty line stands between two of them.
fn source(functions: &[(&str, &[&str])]) -> String {
    let function = |(name, body): &(&str, &[&str])| {
        let body: String = body.iter().map(|line| format!("    {line};\n")).collect();
        format!("fn {name}() {{\n{body}}}\n")
    };
    functions
        .iter()
        .map(function)
        .collect::<Vec<_>>()
        .join("\n")
}

/// A function as a page keeps it that was opened from the list of the file.
fn seen(repository: &Repository, path: &str, name: &str) -> SeenFunction {
    let functions = functions(repository, path);
    let named: Vec<_> = functions
        .into_iter()
        .filter(|seen| seen.function.name == name)
        .collect();
    let [seen] = <[_; 1]>::try_from(named).unwrap();
    seen
}

/// What the page of a function gets on a refresh.
fn function_again(
    repository: &Repository,
    path: &str,
    seen: &SeenFunction,
) -> Result<FunctionDetail, GitError> {
    let query = Query::Function {
        path: RepoPath::new(path),
        committed_as: RepoPath::new(path),
        seen: seen.clone(),
    };
    repository.answer(&query).map(|answer| match answer {
        Answer::Function(detail) => detail,
        other => panic!("{other:?}"),
    })
}

fn function_subjects(detail: &FunctionDetail) -> Vec<&str> {
    let commits = detail.commits.iter();
    commits.map(|found| found.commit.subject.as_str()).collect()
}

fn function(repository: &Repository, path: &str, name: &str) -> FunctionDetail {
    function_again(repository, path, &seen(repository, path, name)).unwrap()
}

#[test]
fn follows_a_function_to_the_commit_that_added_it() {
    let fixture = Fixture::new();
    let commit = |path: &str, functions: &[(&str, &[&str])], message: &str| {
        fixture.write(path, source(functions));
        fixture.commit(message);
    };
    let rake: (&str, &[&str]) = ("rake", &["1", "2"]);
    commit("garden.rs", &[rake], "without it");
    commit("garden.rs", &[rake, ("sweep", &["1", "2", "3"])], "add it");
    let rake: (&str, &[&str]) = ("rake", &["1", "2", "3", "4"]);
    commit("garden.rs", &[rake, ("sweep", &["1", "2", "3"])], "move it");
    let sweep: (&str, &[&str]) = ("sweep", &["one", "2", "3"]);
    commit("garden.rs", &[rake, sweep], "change it\n\nbecause");
    let after: (&str, &[&str]) = ("water", &["one", "2", "3"]);
    commit("garden.rs", &[rake, sweep, after], "add one after it");
    let before: (&str, &[&str]) = ("trim", &["one", "2", "3"]);
    commit(
        "garden.rs",
        &[rake, before, sweep, after],
        "add one before it",
    );
    fixture.git(&["mv", "garden.rs", "庭.rs"]);
    fixture.commit("rename the file");
    let sweep: (&str, &[&str]) = ("sweep", &["one", "2", "three"]);
    commit("庭.rs", &[rake, before, sweep, after], "last");
    fixture.git(&["tag", "v1"]);
    fixture.write("庭.rs", "");
    let repository = fixture.open();

    let detail = function(&repository, "庭.rs", "sweep");

    let whole = history(&repository);
    let expected: Vec<FunctionCommit> = ["last", "change it", "add it"]
        .iter()
        .map(|subject| whole.iter().find(|c| c.subject == *subject).unwrap())
        .cloned()
        .enumerate()
        .map(|(nth, commit)| FunctionCommit {
            commit,
            nth,
            own_lines: None,
        })
        .collect();
    assert_eq!(expected[1].commit.body, "because");
    assert_eq!(expected[0].commit.refs.len(), 2);
    assert_eq!(
        detail,
        FunctionDetail {
            tip: whole[0].sha.clone(),
            path: RepoPath::new("庭.rs"),
            function: Function {
                name: "sweep".to_owned(),
                lines: 14..=18,
            },
            commits: expected,
        }
    );
}

/// The page keeps the function as it was when it was opened, and asks again on every refresh.
#[test]
fn an_open_function_is_found_again_after_a_commit() {
    let sweep: (&str, &[&str]) = ("sweep", &["1", "2", "3", "4"]);
    let changed: (&str, &[&str]) = ("sweep", &["1", "2", "3", "four"]);
    let renamed: (&str, &[&str]) = ("brush", &["1", "2", "3", "4"]);
    let rake: (&str, &[&str]) = ("rake", &["5"]);
    let another = "impl Broom {\n    fn sweep() {\n        6;\n    }\n}\n\n".to_owned();
    let found = |name: &str, lines, subjects: &[&str]| {
        let subjects = subjects.iter().map(|subject| (*subject).to_owned());
        Ok((name.to_owned(), lines, subjects.collect::<Vec<_>>()))
    };
    let gone = || {
        Err(GitError::NoSuchFunction {
            name: "sweep".to_owned(),
            path: RepoPath::new("garden.rs"),
        })
    };
    for (commit, content, expected) in [
        (
            "nothing",
            source(&[sweep]),
            found("sweep", 1..=6, &["始まり"]),
        ),
        (
            "move",
            source(&[rake, sweep]),
            found("sweep", 5..=10, &["始まり"]),
        ),
        (
            "change",
            source(&[changed]),
            found("sweep", 1..=6, &["change", "始まり"]),
        ),
        (
            "rename",
            source(&[rake, renamed]),
            found("brush", 5..=10, &["rename", "始まり"]),
        ),
        (
            "add one of the same name",
            another + &source(&[sweep]),
            found("sweep", 7..=12, &["始まり"]),
        ),
        ("delete", source(&[rake]), gone()),
        ("delete all", String::new(), gone()),
    ] {
        let fixture = Fixture::new();
        fixture.write("garden.rs", source(&[sweep]));
        fixture.commit("始まり");
        let repository = fixture.open();
        let seen = seen(&repository, "garden.rs", "sweep");
        fixture.write("garden.rs", content);
        let tip = fixture.commit(commit);

        let answer = function_again(&repository, "garden.rs", &seen);

        let answer = answer.map(|detail| {
            assert_eq!(detail.tip, tip);
            let subjects = function_subjects(&detail).into_iter().map(str::to_owned);
            let subjects = subjects.collect::<Vec<_>>();
            (detail.function.name, detail.function.lines, subjects)
        });
        assert_eq!(answer, expected, "{commit}");
    }
}

#[test]
fn an_open_function_is_gone_with_its_file_and_with_the_last_commit() {
    let fixture = Fixture::new();
    fixture.write("garden.rs", source(&[("sweep", &["1"])]));
    fixture.commit("始まり");
    let repository = fixture.open();
    let seen = seen(&repository, "garden.rs", "sweep");
    let gone = Err(GitError::NoSuchFunction {
        name: "sweep".to_owned(),
        path: RepoPath::new("garden.rs"),
    });

    fixture.git(&["switch", "--quiet", "--orphan", "empty"]);
    assert_eq!(function_again(&repository, "garden.rs", &seen), gone);
    fixture.commit("without the file");
    let answer = function_again(&repository, "garden.rs", &seen);
    assert_eq!(answer, gone);
    assert_eq!(
        answer.unwrap_err().to_string(),
        "function sweep no longer exists in garden.rs"
    );
}

#[test]
fn an_open_function_has_the_history_of_the_branch_that_is_checked_out() {
    let fixture = Fixture::new();
    let sweep = |line: &str| source(&[("sweep", &["1", line])]);
    fixture.write("garden.rs", sweep("2"));
    fixture.commit("始まり");
    fixture.git(&["branch", "other"]);
    fixture.write("garden.rs", sweep("two"));
    fixture.commit("at once");
    let repository = fixture.open();
    let seen = seen(&repository, "garden.rs", "sweep");
    fixture.git(&["switch", "--quiet", "other"]);
    fixture.write("garden.rs", sweep("zwei"));
    fixture.commit("a detour");
    fixture.write("garden.rs", sweep("two"));
    let tip = fixture.commit("the same in the end");

    let detail = function_again(&repository, "garden.rs", &seen).unwrap();

    assert_eq!(detail.tip, tip);
    assert_eq!(detail.function, seen.function);
    assert_eq!(
        function_subjects(&detail),
        ["the same in the end", "a detour", "始まり"]
    );
}

/// The page keeps the names of the file too.
#[test]
fn an_open_function_is_found_after_the_rename_of_its_file_is_committed() {
    let fixture = Fixture::new();
    let sweep: (&str, &[&str]) = ("sweep", &["1", "2", "3", "4", "5"]);
    fixture.write("old.rs", source(&[sweep]));
    fixture.commit("始まり");
    fixture.git(&["mv", "old.rs", "new.rs"]);
    let repository = fixture.open();
    let [seen] = <[_; 1]>::try_from(functions_of(&repository, "new.rs", "old.rs")).unwrap();
    let query = Query::Function {
        path: RepoPath::new("new.rs"),
        committed_as: RepoPath::new("old.rs"),
        seen,
    };
    let ask = || match repository.answer(&query) {
        Ok(Answer::Function(detail)) => (
            detail.path.display(),
            detail.function.lines,
            detail.commits.len(),
        ),
        other => panic!("{other:?}"),
    };
    assert_eq!(ask(), ("old.rs".to_owned(), 1..=7, 1));

    fixture.write("new.rs", source(&[("rake", &["1"]), sweep]));
    fixture.commit("rename");
    assert_eq!(ask(), ("new.rs".to_owned(), 5..=11, 1));
}

/// What the commit with this index in the history of a function did to it.
fn function_diff(
    repository: &Repository,
    detail: &FunctionDetail,
    index: usize,
) -> Result<Patch, GitError> {
    let found = &detail.commits[index];
    let query = Query::Diff(DiffTarget {
        path: detail.path.clone(),
        old_path: None,
        range: DiffRange::Function {
            tip: detail.tip.clone(),
            lines: detail.function.lines.clone(),
            commit: found.commit.sha.clone(),
            nth: found.nth,
            own_lines: found.own_lines.clone(),
        },
    });
    repository.answer(&query).map(|answer| match answer {
        Answer::Diff(patch) => patch,
        other => panic!("{other:?}"),
    })
}

/// Every commit in the history of a function by its subject, with the lines of its patch. The patch
/// says nothing about the rest of the file.
fn function_patches(repository: &Repository, path: &str, name: &str) -> Vec<(String, Vec<String>)> {
    let detail = function(repository, path, name);
    let whole = history(repository);
    let patch = |(index, FunctionCommit { commit, .. }): (usize, &FunctionCommit)| {
        assert!(whole.contains(commit), "{commit:?} is not as elsewhere");
        let patch = function_diff(repository, &detail, index).unwrap();
        assert_eq!(patch.notes, [""; 0]);
        assert!(!patch.truncated);
        let [hunk] = &patch.hunks[..] else {
            panic!("{} has not one hunk: {patch:#?}", commit.subject);
        };
        assert_eq!(hunk.context, "", "it would name a neighbour");
        assert_eq!(hunk.new_start, hunk.lines[0].new);
        (commit.subject.clone(), written(&patch))
    };
    detail.commits.iter().enumerate().map(patch).collect()
}

/// To compare with the answer of [`function_patches`].
fn patches(expected: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    let own = |lines: &[&str]| lines.iter().map(|line| (*line).to_owned()).collect();
    let owned = |(subject, lines): &(&str, &[&str])| ((*subject).to_owned(), own(lines));
    expected.iter().map(owned).collect()
}

/// Every commit here changes, adds or deletes a neighbour too, and one of them renames the file.
#[test]
fn a_commit_in_the_history_of_a_function_shows_what_it_did_to_that_function_only() {
    let fixture = Fixture::new();
    fixture.write(
        "garden.rs",
        source(&[("rake", &["1"]), ("sweep", &["1", "2", "3"])]),
    );
    fixture.commit("始まり");
    let water: (&str, &[&str]) = ("water", &["4", "5", "6"]);
    fixture.write(
        "garden.rs",
        source(&[("rake", &["one"]), ("sweep", &["one", "2", "3"]), water]),
    );
    fixture.commit("change");
    fixture.git(&["mv", "garden.rs", "庭.rs"]);
    fixture.write(
        "庭.rs",
        source(&[("rake", &["one", "2"]), ("sweep", &["one", "two", "3"])]),
    );
    fixture.commit("rename");
    fixture.write("庭.rs", source(&[("sweep", &["one", "two", "three"])]));
    fixture.commit("alone");

    assert_eq!(
        function_patches(&fixture.open(), "庭.rs", "sweep"),
        patches(&[
            (
                "alone",
                &[
                    " fn sweep() {",
                    "     one;",
                    "     two;",
                    "-    3;",
                    "+    three;",
                    " }"
                ]
            ),
            (
                "rename",
                &[
                    " fn sweep() {",
                    "     one;",
                    "-    2;",
                    "+    two;",
                    "     3;",
                    " }"
                ]
            ),
            (
                "change",
                &[
                    " fn sweep() {",
                    "-    1;",
                    "+    one;",
                    "     2;",
                    "     3;",
                    " }"
                ]
            ),
            (
                "始まり",
                &["+fn sweep() {", "+    1;", "+    2;", "+    3;", "+}"]
            ),
        ])
    );
}

const RAKE: (&str, &[&str]) = ("rake", &["7", "8"]);
const WATER: (&str, &[&str]) = ("water", &["4", "5", "6"]);

/// git has no patch for these merges. They show what they did to their first parent, and the whole
/// function around it as every other commit does.
#[test]
fn a_merge_in_the_history_of_a_function_shows_what_it_did_to_its_first_parent() {
    let fixture = Fixture::new();
    let commit = |functions: &[(&str, &[&str])], message: &str| {
        fixture.write("garden.rs", source(functions));
        fixture.commit(message);
    };
    commit(&[RAKE, ("sweep", &["1", "2", "3", "4", "5"])], "始まり");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    commit(&[RAKE, ("sweep", &["side", "2", "3", "4", "5"])], "side");
    fixture.git(&["switch", "--quiet", "main"]);
    commit(&[RAKE, ("sweep", &["main", "2", "3", "4", "5"])], "main");
    let merge = fixture.git_in(&fixture.root(), &["merge", "side"]);
    assert!(!merge.status.success());
    let both: (&str, &[&str]) = ("sweep", &["both", "2", "3", "4", "5"]);
    commit(&[RAKE, both], "merge");
    let later: (&str, &[&str]) = ("sweep", &["both", "2", "3", "4", "5", "6"]);
    commit(&[WATER, RAKE, later], "later");
    let repository = fixture.open();
    let merged = [
        " fn sweep() {",
        "-    main;",
        "+    both;",
        "     2;",
        "     3;",
        "     4;",
        "     5;",
        " }",
    ];

    let patches = function_patches(&repository, "garden.rs", "sweep");
    let order: Vec<_> = patches.iter().map(|(subject, _)| subject).collect();
    assert_eq!(order, ["later", "merge", "main", "side", "始まり"]);
    assert_eq!(patches[1].1, merged);

    // The end of the function looks like that of a new neighbour, seen from the merge.
    let later: (&str, &[&str]) = ("sweep", &["both", "2", "3", "4", "new"]);
    commit(&[WATER, RAKE, later, ("brush", &["1"])], "change the end");
    commit(&[WATER, RAKE, later, ("brush", &["5"])], "elsewhere");
    let patches = function_patches(&repository, "garden.rs", "sweep");
    assert_eq!(patches[2].0, "merge");
    assert_eq!(patches[2].1, merged);
}

/// Between the merge and the last commit nothing of the function has stayed, not even its name, and
/// another one looks like it.
#[test]
fn a_merge_is_shown_although_the_function_was_written_anew_since() {
    let fixture = Fixture::new();
    let commit = |functions: &[(&str, &[&str])], message: &str| {
        fixture.write("garden.rs", source(functions));
        fixture.commit(message);
    };
    commit(&[WATER, RAKE, ("sweep", &["1", "2"])], "始まり");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    commit(&[WATER, RAKE, ("sweep", &["side", "2"])], "side");
    fixture.git(&["switch", "--quiet", "main"]);
    commit(&[WATER, RAKE, ("sweep", &["main", "2"])], "main");
    let merge = fixture.git_in(&fixture.root(), &["merge", "side"]);
    assert!(!merge.status.success());
    commit(&[WATER, RAKE, ("sweep", &["both", "2"])], "merge");
    commit(&[WATER, RAKE, ("sweep", &["both", "two"])], "write it anew");
    commit(&[WATER, RAKE, ("sweep", &["three", "two"])], "and more");
    commit(&[WATER, RAKE, ("brush", &["three", "two"])], "rename");
    let copy: (&str, &[&str]) = ("sweep", &["both", "2"]);
    commit(
        &[WATER, RAKE, ("brush", &["three", "two"]), copy],
        "add one like it",
    );

    let patches = function_patches(&fixture.open(), "garden.rs", "brush");

    let order: Vec<_> = patches.iter().map(|(subject, _)| subject).collect();
    assert_eq!(order[..4], ["rename", "and more", "write it anew", "merge"]);
    assert_eq!(
        patches[3].1,
        [" fn sweep() {", "-    main;", "+    both;", "     2;", " }"]
    );
}

/// Attributes can turn the patch of a file off. From 2.54 on git would do that for a function too.
#[test]
fn shows_a_function_of_a_file_that_counts_as_binary() {
    const NAME: &str = "縁側/障子 の\n\"紙\".rs";
    let fixture = Fixture::new();
    fixture.write(".gitattributes", "*.rs -diff\n");
    let commit = |line: &str, message: &str| {
        fixture.write(NAME, source(&[RAKE, ("sweep", &[line]), WATER]));
        fixture.commit(message)
    };
    commit("1", "始まり");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    commit("side", "side");
    fixture.git(&["switch", "--quiet", "main"]);
    commit("main", "main");
    let merge = fixture.git_in(&fixture.root(), &["merge", "side"]);
    assert!(!merge.status.success());
    let merge = commit("both", "merge");
    let repository = fixture.open();
    let file = change(ChangeKind::Modified, NAME, lines(1, 1));
    let of_the_file = diff(&repository, &file, DiffRange::Commit(merge));
    assert_eq!(of_the_file.notes, ["Binary file"]);

    let first = |line| [" fn sweep() {", "-    1;", line, " }"];
    assert_eq!(
        function_patches(&repository, NAME, "sweep"),
        patches(&[
            (
                "merge",
                &[" fn sweep() {", "-    main;", "+    both;", " }"]
            ),
            ("main", &first("+    main;")),
            ("side", &first("+    side;")),
            ("始まり", &["+fn sweep() {", "+    1;", "+}"]),
        ])
    );
}

#[test]
fn shows_a_function_with_any_line_ending_and_without_the_last_one() {
    let fixture = Fixture::new();
    let content = |line: &str, end: &str| {
        format!("fn rake() {{\r\n    7;\r\n}}\r\n\r\nfn sweep() {{\r\n    {line};\r\n}}{end}")
    };
    for (line, end, message) in [
        ("1", "", "始まり"),
        ("2", "", "change"),
        ("2", "\r\n", "end the last line"),
    ] {
        fixture.write("garden.rs", content(line, end));
        fixture.commit(message);
    }

    assert_eq!(
        function_patches(&fixture.open(), "garden.rs", "sweep"),
        patches(&[
            (
                "end the last line",
                &[" fn sweep() {", "     2;", "-}", "+}"]
            ),
            ("change", &[" fn sweep() {", "-    1;", "+    2;", " }"]),
            ("始まり", &["+fn sweep() {", "+    1;", "+}"]),
        ])
    );
}

#[test]
fn does_not_show_another_commit_than_the_one_that_was_asked_for() {
    let fixture = Fixture::new();
    for line in ["1", "2"] {
        fixture.write("garden.rs", source(&[("sweep", &[line])]));
        fixture.commit(line);
    }
    let repository = fixture.open();
    let mut detail = function(&repository, "garden.rs", "sweep");
    assert_eq!(function_subjects(&detail), ["2", "1"]);
    let places = detail.commits.iter().map(|found| found.nth);
    assert_eq!(places.collect::<Vec<_>>(), [0, 1]);

    for (index, nth) in [(0, 1), (1, 0), (1, 2)] {
        detail.commits[index].nth = nth;
        let answer = function_diff(&repository, &detail, index);
        let Err(GitError::Unexpected { command, detail }) = answer else {
            panic!("{answer:?}");
        };
        assert_eq!(command, "log");
        assert!(detail.contains(&format!("number {nth}")), "{detail}");
    }
}

/// The function was once longer than any patch that hiroen reads.
#[test]
fn reads_only_the_beginning_of_an_enormous_patch_of_a_function() {
    const LIMIT: usize = 8 << 20;
    let fixture = Fixture::new();
    let long = "    0123456789;\n".repeat(LIMIT / 16 + 1000);
    fixture.write("garden.rs", format!("fn sweep() {{\n{long}}}\n"));
    fixture.commit("始まり");
    fixture.write("garden.rs", source(&[("sweep", &["1"])]));
    fixture.commit("change");
    let repository = fixture.open();
    let detail = function(&repository, "garden.rs", "sweep");

    for (nth, kind) in [(0, LineKind::Removed), (1, LineKind::Added)] {
        let patch = function_diff(&repository, &detail, nth).unwrap();

        assert!(patch.truncated);
        let shown = &patch.hunks[0].lines;
        let count = shown.iter().filter(|line| line.kind == kind).count();
        assert!(count > LIMIT / 17 - 100 && count <= LIMIT / 16, "{count}");
    }
}

/// The side renames the file and deletes a neighbour, so its first parent knows the file by its old
/// name. Later the file gets a third name, and then so much new text that it does not look like the
/// one of the merge any more.
#[test]
fn a_merge_shows_only_the_function_although_its_file_was_renamed() {
    let fixture = Fixture::new();
    let sweep = |first, last| source(&[("sweep", &[first, "2", "3", "4", "5", "6", last])]);
    let with_neighbours = |neighbour: &str, sweep: String| {
        let below = source(&[WATER, ("prune", &["1"]), ("plant", &["2"])]);
        format!("{neighbour}{sweep}\n{below}")
    };
    let rake = format!("{}\n", source(&[RAKE]));
    fixture.write("one.rs", with_neighbours(&rake, sweep("1", "7")));
    fixture.commit("始まり");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    fixture.git(&["mv", "one.rs", "two.rs"]);
    fixture.write("two.rs", with_neighbours("", sweep("1", "side")));
    fixture.commit("side");
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.write("one.rs", with_neighbours(&rake, sweep("main", "7")));
    fixture.commit("main");
    fixture.git(&["merge", "--quiet", "side", "--message", "merge"]);
    let repository = fixture.open();
    let merged = [
        " fn sweep() {",
        "     main;",
        "     2;",
        "     3;",
        "     4;",
        "     5;",
        "     6;",
        "-    7;",
        "+    side;",
        " }",
    ];
    let patches = function_patches(&repository, "two.rs", "sweep");
    assert_eq!(patches[0].0, "merge");
    assert_eq!(patches[0].1, merged);

    fixture.git(&["mv", "two.rs", "three.rs"]);
    fixture.commit("rename");
    let names: Vec<_> = (0..40).map(|n| format!("new_{n}")).collect();
    let new: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), &["1"][..]))
        .collect();
    let grown = format!("{}\n", source(&new));
    fixture.write("three.rs", with_neighbours(&grown, sweep("main", "side")));
    fixture.commit("grow");
    let patches = function_patches(&repository, "three.rs", "sweep");
    assert_eq!(patches[0].0, "merge");
    assert_eq!(patches[0].1, merged);
}

#[test]
fn a_merge_that_changed_only_a_neighbour_is_not_in_the_history_of_a_function() {
    let fixture = Fixture::new();
    let commit = |functions: &[(&str, &[&str])], message: &str| {
        fixture.write("garden.rs", source(functions));
        fixture.commit(message);
    };
    let sweep = ("sweep", &["1"][..]);
    commit(&[RAKE, WATER, sweep], "始まり");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    commit(&[("rake", &["seven", "8"]), WATER, sweep], "side");
    fixture.git(&["switch", "--quiet", "main"]);
    commit(&[RAKE, WATER, ("sweep", &["one"])], "main");
    fixture.git(&["merge", "--quiet", "side", "--message", "merge"]);
    let repository = fixture.open();
    assert_eq!(file_subjects(&repository, "garden.rs")[0], "merge");

    let detail = function(&repository, "garden.rs", "sweep");

    assert_eq!(function_subjects(&detail), ["main", "始まり"]);
}

/// The commits that the page of a function has after its file had these versions, each with the subject
/// of its commit. Each of them opens.
fn subjects_after(path: &str, versions: &[(&str, &str)], name: &str) -> Vec<String> {
    let fixture = Fixture::new();
    for (subject, content) in versions {
        fixture.write(path, content);
        fixture.commit(subject);
    }
    let patches = function_patches(&fixture.open(), path, name);
    patches.into_iter().map(|(subject, _)| subject).collect()
}

/// git goes on with the lines that were there before the function.
#[test]
fn the_history_of_a_function_ends_with_the_commit_that_added_it() {
    let sweep = "fn sweep() {\n    1;\n    2;\n}\n";
    let changed = "fn sweep() {\n    1;\n    two;\n}\n";
    let rake = "fn rake() {\n    7;\n    8;\n}\n";
    let places = [
        (
            "a comment",
            "// rake\n// sweep\n",
            "// rake\n// sweep here\n",
        ),
        ("the only line", "mod garden;\n", "pub mod garden;\n"),
        (
            "another function",
            rake,
            "fn rake() {\n    seven;\n    8;\n}\n",
        ),
        (
            "something else with the same lines inside",
            "mod sweep {\n    1;\n    2;\n}\n",
            "pub mod sweep {\n    1;\n    2;\n}\n",
        ),
        ("itself, which was deleted", sweep, "// gone\n"),
    ];
    let histories = places.map(|(place, before, reworded)| {
        let versions = [
            ("始まり", before),
            ("reword", reworded),
            ("add", sweep),
            ("change", changed),
        ];
        (place, subjects_after("garden.rs", &versions, "sweep"))
    });
    let expected = places.map(|(place, ..)| (place, vec!["change".to_owned(), "add".to_owned()]));
    assert_eq!(histories, expected);
}

/// git goes on with the lines that the function came with, and they are the history of another one that
/// is still there.
#[test]
fn a_function_that_was_split_off_begins_there() {
    let sweep = source(&[("sweep", &["1", "2", "3", "4"])]);
    let changed = source(&[("sweep", &["1", "2", "3", "four"])]);
    let split = source(&[
        ("prepare", &["1", "2", "3", "four"]),
        ("sweep", &["prepare()", "5"]),
    ]);
    let versions = [
        ("始まり", sweep.as_str()),
        ("change", &changed),
        ("split", &split),
    ];
    assert_eq!(subjects_after("garden.rs", &versions, "prepare"), ["split"]);
}

/// The commits of each function of a Python file after it had these versions, in the order of the file.
fn histories_after(versions: &[(&str, String)]) -> Vec<String> {
    let fixture = Fixture::new();
    for (subject, content) in versions {
        fixture.write("garden.py", content);
        fixture.commit(subject);
    }
    let repository = fixture.open();
    let history = |seen| {
        let detail = function_again(&repository, "garden.py", &seen).unwrap();
        function_subjects(&detail).join(", ")
    };
    let functions = functions(&repository, "garden.py").into_iter();
    functions.map(history).collect()
}

/// For git the end of the first one has become that of the second, which has the same name and the same
/// first line. But the first one is still there, and has more of its lines.
#[test]
fn a_function_below_another_one_of_its_name_begins_with_the_commit_that_added_it() {
    let basic = |last: &str| {
        format!(
            "class Basic:\n    def call(self, r):\n        one(r)\n        two(r)\n        {last}\n"
        )
    };
    let proxy = |first: &str| {
        format!("\nclass Proxy:\n    def call(self, r):\n        {first}\n        return r\n")
    };
    assert_eq!(
        histories_after(&[
            ("始まり", basic("return r")),
            ("add", basic("return 1") + &proxy("r.proxy()")),
            ("change", basic("return 1") + &proxy("r.proxied()")),
        ]),
        ["add, 始まり", "change, add"]
    );
}

/// The declarations have its name and stand where its first line was, but it has the lines.
#[test]
fn a_function_with_new_declarations_above_it_keeps_its_history() {
    let body = "        one()\n        two()\n        return 1\n";
    let declarations =
        "    def get(self, size: int) -> int: ...\n    def get(self, size: str) -> str: ...\n";
    let old = format!("class Garden:\n    def get(self, size=1):\n{body}");
    let new =
        format!("class Garden:\n{declarations}    def get(self, size: int = 1) -> int:\n{body}");
    assert_eq!(
        histories_after(&[("始まり", old), ("types", new)]),
        ["types", "types", "types, 始まり"]
    );
}

/// The last commit indents the whole file anew, and from there on git follows all of it. Every function
/// has the same first line.
#[test]
fn a_function_among_others_with_the_same_first_line_has_its_own_history() {
    let plugins = |indent: &str, names: &[&str]| {
        let plugin = |name: &&str| {
            ["{", "config = function()", "  setup()", name, "end,", "},"]
                .map(|line| format!("{indent}{line}\n"))
                .concat()
        };
        let plugins: String = names.iter().map(plugin).collect();
        format!("return {{\n{plugins}}}\n")
    };
    let fixture = Fixture::new();
    for (subject, indent, names) in [
        ("始まり", "  ", ["  one()", "  two()"].as_slice()),
        ("add", "  ", &["  one()", "  new()", "  two()"]),
        ("indent", "\t", &["  one()", "  new()", "  two()"]),
    ] {
        fixture.write("plugins.lua", plugins(indent, names));
        fixture.commit(subject);
    }
    let repository = fixture.open();
    let seen = functions(&repository, "plugins.lua").swap_remove(1);

    let detail = function_again(&repository, "plugins.lua", &seen).unwrap();

    assert_eq!(function_subjects(&detail), ["indent", "add"]);
}

/// What stands around a method says that it is one.
#[test]
fn the_history_of_a_method_ends_with_the_commit_that_added_it() {
    let class = |inside: &str| format!("class Garden {{\n{inside}}}\n");
    let field = class("  leaves = 1;\n");
    let more = class("  leaves = 2;\n");
    let method = class("  sweep() {\n    return 1;\n  }\n");
    let versions = [
        ("始まり", field.as_str()),
        ("reword", &more),
        ("add", &method),
    ];
    assert_eq!(subjects_after("garden.ts", &versions, "sweep"), ["add"]);
}

/// It was a function before, too.
#[test]
fn a_function_with_another_first_line_keeps_its_history() {
    for (path, before, after, name) in [
        (
            "garden.rs",
            "fn sweep() {\n    1;\n    2;\n}\n",
            "fn brush() {\n    1;\n    2;\n}\n",
            "brush",
        ),
        (
            "garden.rs",
            "fn sweep() {\n    1;\n    2;\n}\n",
            "pub fn sweep(\n    broom: Broom,\n    leaves: u32,\n) -> bool {\n    3;\n}\n",
            "sweep",
        ),
        (
            "garden.ts",
            "class Garden {\n  sweep() {\n    return 1;\n  }\n}\n",
            "class Garden {\n  brush() {\n    return 1;\n  }\n}\n",
            "brush",
        ),
        (
            "garden.py",
            "class Garden:\n    def sweep(self):\n        return 1\n",
            "class Garden:\n    def sweep(self, broom):\n        return broom\n",
            "sweep",
        ),
    ] {
        let versions = [("始まり", before), ("rewrite", after)];
        let subjects = subjects_after(path, &versions, name);
        assert_eq!(subjects, ["rewrite", "始まり"], "{after}");
    }
}

/// One commit indents the whole class anew, and no empty line stands between its methods. For git it is one
/// block of other lines, so before that commit git follows all of them.
#[test]
fn a_function_has_only_its_own_history_before_its_file_was_indented_anew() {
    let class = |indent: &str, rake: &[&str], sweep: &[&str]| {
        let method = |name: &str, body: &[&str]| {
            let body = body.iter().map(|line| format!("{indent}{indent}{line}\n"));
            format!("{indent}def {name}(self):\n{}", body.collect::<String>())
        };
        let (rake, sweep) = (method("rake", rake), method("sweep", sweep));
        format!("class Garden:\n{rake}{sweep}")
    };
    let fixture = Fixture::new();
    for (subject, content) in [
        ("始まり", class("  ", &["1", "2"], &["7", "8"])),
        ("neighbour", class("  ", &["one", "2"], &["7", "8"])),
        ("both", class("  ", &["one", "two"], &["7", "eight"])),
        ("indent", class("    ", &["one", "two"], &["7", "eight"])),
    ] {
        fixture.write("garden.py", content);
        fixture.commit(subject);
    }

    let found = function_patches(&fixture.open(), "garden.py", "sweep");

    // What was there before the indentation depends on the version of git.
    assert_eq!(found[0].0, "indent");
    assert_eq!(
        found[1..],
        patches(&[
            (
                "both",
                &["   def sweep(self):", "     7", "-    8", "+    eight"]
            ),
            ("始まり", &["+  def sweep(self):", "+    7", "+    8"]),
        ])
    );
}

/// The last commit removed the function above together with the first line of this one, so git follows
/// both before. From 2.54 on it lists the commit above that only added a third one, and has no patch for
/// it.
#[test]
fn a_commit_for_which_git_has_no_patch_did_not_change_the_function() {
    let class = |methods: &[&str]| format!("class Garden:\n{}", methods.join("\n"));
    let rake = "  @cached\n  def rake(self):\n    1\n";
    let water = "  @cached\n  def water(self):\n    0\n";
    let sweep = "  def sweep(self):\n    7\n    8\n";
    let changed = "  def sweep(self, broom):\n    7\n    8\n";
    let versions = [
        ("始まり", class(&[rake, sweep])),
        ("neighbour", class(&[water, rake, sweep])),
        ("change", class(&[water, changed])),
    ];
    let versions = versions
        .each_ref()
        .map(|(subject, text)| (*subject, text.as_str()));
    assert_eq!(
        subjects_after("garden.py", &versions, "sweep"),
        ["change", "始まり"]
    );
}

/// The new text has an empty line above the function. git takes it for the one that was inside, and so
/// it follows only the lines below that one. The first line is right above them.
#[test]
fn a_function_whose_first_lines_were_all_rewritten_keeps_its_history() {
    let rake = "class Garden:\n    def rake(self):\n        rake()\n";
    let with_sweep = |middle: &str| {
        let sweep = "    def sweep(self):\n        prepare()\n\n        sweep()\n";
        format!("{rake}\n{sweep}        {middle}()\n        check()\n")
    };
    let (once, twice) = (with_sweep("once"), with_sweep("twice"));
    let rewritten = "class Garden:\n    def rake(self):\n        prepare()\n\n\
                     \x20   def sweep(self, broom):\n        sweep_with(broom)\n\
                     \x20       twice()\n        check()\n";
    let versions = [
        ("始まり", rake),
        ("add", &once),
        ("change", &twice),
        ("rewrite", rewritten),
    ];
    assert_eq!(
        subjects_after("garden.py", &versions, "sweep"),
        ["rewrite", "change", "add"]
    );

    // All lines that git follows were there before, as the end of another function.
    let longer_rake = format!("{rake}        sweep()\n        once()\n        check()\n");
    let versions = [
        ("始まり", longer_rake.as_str()),
        ("split", &twice),
        ("rewrite", rewritten),
    ];
    assert_eq!(
        subjects_after("garden.py", &versions, "sweep"),
        ["rewrite", "split"]
    );
}

/// Each branch added the function in the place of a comment, and git lists by date. So a commit about
/// the comment on one branch stands between the two that added the function.
#[test]
fn a_function_that_two_branches_added_has_both_commits_and_nothing_older() {
    let fixture = Fixture::new();
    let commit = |content: &str, message: &str| {
        fixture.write("garden.rs", content);
        fixture.commit(message);
    };
    let sweep = |line: &str| source(&[("sweep", &[line])]);
    commit("// rake\n", "始まり");
    fixture.git(&["branch", "side"]);
    commit(&sweep("main"), "add on main");
    fixture.git(&["switch", "--quiet", "side"]);
    commit("// rake and sweep\n", "reword on the side");
    commit(&sweep("side"), "add on the side");
    fixture.git(&["switch", "--quiet", "main"]);
    let merge = fixture.git_in(&fixture.root(), &["merge", "side"]);
    assert!(!merge.status.success());
    commit(&sweep("both"), "merge");

    assert_eq!(
        function_patches(&fixture.open(), "garden.rs", "sweep"),
        patches(&[
            (
                "merge",
                &[" fn sweep() {", "-    main;", "+    both;", " }"]
            ),
            (
                "add on the side",
                &["-// rake and sweep", "+fn sweep() {", "+    side;", "+}"]
            ),
            (
                "add on main",
                &["-// rake", "+fn sweep() {", "+    main;", "+}"]
            ),
        ])
    );
}

/// The first line of the merge is that of neither parent.
#[test]
fn a_function_whose_first_line_was_merged_keeps_the_history_of_both_branches() {
    let fixture = Fixture::new();
    let commit = |arguments: &str, message: &str| {
        let content = format!("fn sweep({arguments}) {{\n    1;\n}}\n");
        fixture.write("garden.rs", content);
        fixture.commit(message);
    };
    commit("", "始まり");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    commit("broom: u32", "side");
    fixture.git(&["switch", "--quiet", "main"]);
    commit("leaves: u32", "main");
    let merge = fixture.git_in(&fixture.root(), &["merge", "side"]);
    assert!(!merge.status.success());
    commit("broom: u32, leaves: u32", "merge");

    let patches = function_patches(&fixture.open(), "garden.rs", "sweep");
    let order: Vec<_> = patches.iter().map(|(subject, _)| subject).collect();
    assert_eq!(order, ["merge", "main", "side", "始まり"]);
}

/// The page with the history of what a person looks at.
fn history_of(repository: &Repository, origin: Origin) -> Destination {
    let query = Query::HistoryOf(origin.into());
    match repository.answer(&query).unwrap() {
        Answer::HistoryOf(destination) => destination,
        other => panic!("{other:?}"),
    }
}

/// A row with a file, which a commit or two can have renamed.
fn file_row(path: &str, old_path: Option<&str>, range: DiffRange) -> Origin {
    Origin {
        target: DiffTarget {
            path: RepoPath::new(path),
            old_path: old_path.map(RepoPath::new),
            range,
        },
        line: None,
        page: None,
    }
}

/// The page of a file as it opens from elsewhere.
fn page_of_file(repository: &Repository, path: &str, committed_as: &str) -> Destination {
    let file = FileName {
        path: RepoPath::new(path),
        committed_as: RepoPath::new(committed_as),
    };
    let FileName { path, committed_as } = file.clone();
    match repository.answer(&Query::File { path, committed_as }) {
        Ok(Answer::File(commits)) => Destination::File {
            file,
            commits,
            without: None,
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_file_of_an_older_commit_has_its_history_under_the_same_name() {
    let fixture = Fixture::new();
    fixture.write("garden.rs", "1\n");
    let first = fixture.commit("始まり");
    fixture.write("garden.rs", "2\n");
    fixture.commit("change");
    let repository = fixture.open();

    let row = file_row("garden.rs", None, DiffRange::Commit(first));
    let page = history_of(&repository, row);

    assert_eq!(page, page_of_file(&repository, "garden.rs", "garden.rs"));
    assert_eq!(
        file_subjects(&repository, "garden.rs"),
        ["change", "始まり"]
    );
}

/// The first and the last content have no line in common, so only the commits in between can tell.
#[test]
fn a_file_of_an_older_commit_is_found_under_the_name_it_has_now() {
    let fixture = Fixture::new();
    let change = |path: &str, content: &str, message: &str| {
        fixture.write(path, content);
        fixture.commit(message)
    };
    let rename = |old: &str, new: &str| {
        fixture.git(&["mv", old, new]);
        fixture.commit(&format!("rename to {new}"))
    };
    fs::create_dir(fixture.root().join("部屋")).unwrap();
    let first = change("初め.txt", "1\n2\n3\n4\n", "始まり");
    change("初め.txt", "1\n2\nthree\nfour\n", "the second half");
    rename("初め.txt", "部屋/二.txt");
    let second = change("部屋/二.txt", "one\ntwo\nthree\nfour\n", "the first half");
    change("other", "1\n", "elsewhere");
    let repository = fixture.open();
    let open = |path: &str, commit: &Sha| {
        history_of(
            &repository,
            file_row(path, None, DiffRange::Commit(commit.clone())),
        )
    };
    let once = page_of_file(&repository, "部屋/二.txt", "部屋/二.txt");
    assert_eq!(open("初め.txt", &first), once);

    rename("部屋/二.txt", "三.txt");
    change("三.txt", "one\ntwo\ndrei\nvier\n", "the second half again");

    let twice = page_of_file(&repository, "三.txt", "三.txt");
    assert_eq!(open("初め.txt", &first), twice);
    assert_eq!(open("部屋/二.txt", &second), twice);
    assert_eq!(file_subjects(&repository, "三.txt").len(), 6);
}

/// Each commit deletes another file too.
#[test]
fn a_file_that_is_gone_has_the_history_of_its_last_name() {
    let fixture = Fixture::new();
    fixture.write("old.rs", "1\n2\n3\n");
    fixture.write("another.rs", "another\n");
    fixture.write("other.rs", "other\n");
    let first = fixture.commit("始まり");
    fixture.git(&["mv", "old.rs", "new.rs"]);
    fixture.git(&["rm", "--quiet", "another.rs"]);
    fixture.commit("rename");
    fixture.git(&["rm", "--quiet", "new.rs", "other.rs"]);
    fixture.commit("delete");
    let repository = fixture.open();
    let open = |path: &str| {
        let range = DiffRange::Commit(first.clone());
        history_of(&repository, file_row(path, None, range))
    };

    assert_eq!(
        open("other.rs"),
        page_of_file(&repository, "other.rs", "other.rs")
    );
    assert_eq!(
        open("old.rs"),
        page_of_file(&repository, "new.rs", "new.rs")
    );
    assert_eq!(
        file_subjects(&repository, "new.rs"),
        ["delete", "rename", "始まり"]
    );

    fixture.write("old.rs", "again\n");
    fixture.commit("again");
    assert_eq!(
        open("old.rs"),
        page_of_file(&repository, "old.rs", "old.rs")
    );
}

/// The one merge brings a rename from its second parent. The other one is the only commit that renames,
/// so both of its parents have the old name.
#[test]
fn a_file_is_found_under_the_name_that_a_merge_gave_it() {
    for is_the_merge_itself in [false, true] {
        let fixture = Fixture::new();
        fixture.write("old.rs", "1\n2\n3\n4\n5\n6\n");
        let first = fixture.commit("始まり");
        fixture.git(&["switch", "--quiet", "--create", "side"]);
        if is_the_merge_itself {
            fixture.write("side", "side\n");
        } else {
            fixture.git(&["mv", "old.rs", "new.rs"]);
        }
        fixture.commit("side");
        fixture.git(&["switch", "--quiet", "main"]);
        fixture.write("old.rs", "one\n2\n3\n4\n5\n6\n");
        fixture.commit("main");
        fixture.git(&["merge", "--quiet", "--no-commit", "side"]);
        if is_the_merge_itself {
            fixture.git(&["mv", "old.rs", "new.rs"]);
        }
        fixture.commit("merge");
        let repository = fixture.open();

        let row = file_row("old.rs", None, DiffRange::Commit(first));
        let page = history_of(&repository, row);

        assert_eq!(page, page_of_file(&repository, "new.rs", "new.rs"));
    }
}

/// Seen from its first parent, such a merge only edits the file, adds it, or deletes it beside a new one.
#[test]
fn a_file_is_found_past_a_merge_that_does_not_say_where_it_went() {
    let start = || {
        let fixture = Fixture::new();
        fixture.write("old.rs", "1\n2\n3\n4\n5\n6\n");
        let first = fixture.commit("始まり");
        fixture.git(&["switch", "--quiet", "--create", "side"]);
        (fixture, first)
    };
    let merge = |fixture: &Fixture| {
        fixture.git(&["merge", "--quiet", "--no-ff", "side", "--message", "merge"]);
    };
    let assert_found = |fixture: &Fixture, name: &str, commit: Sha, now: &str| {
        let repository = fixture.open();
        let row = file_row(name, None, DiffRange::Commit(commit));
        let page = page_of_file(&repository, now, now);
        assert_eq!(history_of(&repository, row), page);
    };

    let (fixture, first) = start();
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.git(&["mv", "old.rs", "new.rs"]);
    fixture.commit("rename");
    fixture.git(&["switch", "--quiet", "side"]);
    fixture.write("old.rs", "1\n2\n3\n4\n5\nsix\n");
    fixture.commit("edit under the old name");
    fixture.git(&["switch", "--quiet", "main"]);
    merge(&fixture);
    assert_found(&fixture, "old.rs", first, "new.rs");

    let (fixture, _) = start();
    fixture.write("seed.rs", "a\nb\nc\n");
    let seed = fixture.commit("only on this branch");
    fixture.git(&["mv", "seed.rs", "flower.rs"]);
    fixture.commit("rename");
    fixture.git(&["switch", "--quiet", "main"]);
    merge(&fixture);
    assert_found(&fixture, "seed.rs", seed, "flower.rs");

    let (fixture, first) = start();
    fixture.git(&["mv", "old.rs", "new.rs"]);
    fixture.commit("rename");
    fixture.write("new.rs", "written\nanew\n");
    fixture.commit("rewrite");
    fixture.git(&["switch", "--quiet", "main"]);
    merge(&fixture);
    assert_found(&fixture, "old.rs", first, "new.rs");
}

/// git then takes the name for the folder, and the last commit for it is about another file in there.
#[test]
fn a_file_is_found_in_the_folder_that_has_its_name_now() {
    let fixture = Fixture::new();
    fixture.write("bin", "1\n2\n3\n");
    let first = fixture.commit("始まり");
    fixture.git(&["mv", "bin", "tool"]);
    fs::create_dir(fixture.root().join("bin")).unwrap();
    fixture.git(&["mv", "tool", "bin/tool"]);
    fixture.commit("into a folder");
    fixture.write("bin/other", "other\n");
    fixture.commit("another file");
    fixture.git(&["rm", "--quiet", "bin/other"]);
    fixture.commit("it goes");
    let repository = fixture.open();

    let row = file_row("bin", None, DiffRange::Commit(first));
    let page = history_of(&repository, row);

    assert_eq!(page, page_of_file(&repository, "bin/tool", "bin/tool"));
}

/// One parent of the last commit renamed the file, the other one renamed it back, and the merge has it
/// under neither name. So the end of each name is the start of the other one.
#[test]
fn a_file_that_was_renamed_in_a_circle_has_one_of_its_names() {
    let fixture = Fixture::new();
    fixture.write("one.rs", "1\n2\n3\n");
    fixture.write("other.rs", "other\n");
    let first = fixture.commit("始まり");
    fixture.git(&["mv", "one.rs", "two.rs"]);
    let there = fixture.commit("there");
    fixture.git(&["mv", "two.rs", "one.rs"]);
    let back = fixture.commit("and back");
    fixture.git(&["rm", "--quiet", "one.rs"]);
    let tree = fixture.git(&["write-tree"]);
    let parents = ["-p", there.as_str(), "-p", back.as_str()];
    let merge = [
        &["commit-tree", "-m", "merge"],
        &parents[..],
        &[tree.trim()],
    ]
    .concat();
    let merge = fixture.git(&merge);
    fixture.git(&["reset", "--quiet", "--hard", merge.trim()]);
    let repository = fixture.open();

    let row = file_row("one.rs", None, DiffRange::Commit(first));
    let page = history_of(&repository, row);

    assert_eq!(page, page_of_file(&repository, "two.rs", "two.rs"));
}

/// The main branch has a folder where the other one has a file.
#[test]
fn a_file_of_another_branch_is_found_only_if_this_one_ever_had_it() {
    let fixture = Fixture::new();
    fixture.write("garden.rs", "1\n2\n3\n4\n5\n6\n");
    fixture.write("pond.rs", "pond\n");
    fixture.write("folder/inside", "inside\n");
    let base = fixture.commit("始まり");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    fixture.git(&["rm", "--quiet", "-r", "folder"]);
    fixture.write("folder", "a file\n");
    fixture.write("new.rs", "new\n");
    fixture.write("pond.rs", "side\n");
    fixture.commit("new files");
    fixture.git(&["mv", "garden.rs", "庭.rs"]);
    fixture.commit("rename");
    fixture.write("庭.rs", "one\n2\n3\n4\n5\n6\n");
    let side = fixture.commit("change");
    fixture.git(&["switch", "--quiet", "main"]);
    let repository = fixture.open();
    let since_base = DiffRange::Between {
        old: base,
        new: side.clone(),
    };
    let open = |path: &str, old_path: Option<&str>, range: &DiffRange| {
        history_of(&repository, file_row(path, old_path, range.clone()))
    };
    let page = |path: &str| page_of_file(&repository, path, path);

    assert_eq!(open("pond.rs", None, &since_base), page("pond.rs"));
    for name in ["new.rs", "folder"] {
        assert_eq!(open(name, None, &since_base), Destination::Nowhere);
    }
    let garden = Some("garden.rs");
    assert_eq!(open("庭.rs", garden, &since_base), page("garden.rs"));
    let last = DiffRange::Commit(side);
    assert_eq!(open("庭.rs", None, &last), page("garden.rs"));

    fixture.git(&["mv", "garden.rs", "park.rs"]);
    fixture.commit("another name here");
    assert_eq!(open("庭.rs", garden, &since_base), page("park.rs"));
}

/// The rows of a list of changes, by name.
fn changed_rows(changes: &[ChangedFile], work_tree: &Path) -> Vec<(String, Origin)> {
    let row = |file: &ChangedFile| {
        let work_tree = work_tree.to_owned();
        let range = match file.kind {
            ChangeKind::Untracked => DiffRange::Untracked { work_tree },
            _ => DiffRange::Uncommitted { work_tree },
        };
        let old_path = file.old_path.as_ref().map(RepoPath::display);
        let path = file.path.display();
        (path.clone(), file_row(&path, old_path.as_deref(), range))
    };
    let mut rows: Vec<_> = changes.iter().map(row).collect();
    rows.sort_by(|(one, _), (other, _)| one.cmp(other));
    rows
}

/// The other work tree has one rename that is committed and one that is not.
#[test]
fn a_file_of_another_work_tree_has_the_history_it_has_here() {
    let fixture = Fixture::new();
    for name in ["a.rs", "b.rs", "c.rs"] {
        fixture.write(name, format!("{name}\n2\n3\n4\n5\n"));
    }
    fixture.commit("始まり");
    let tree = add_worktree(&fixture, "tree", &["-b", "作業"]);
    assert!(
        fixture
            .git_in(&tree, &["mv", "b.rs", "committed.rs"])
            .status
            .success()
    );
    commit_in(&fixture, &tree, "rename");
    let staged = fixture.git_in(&tree, &["mv", "c.rs", "staged.rs"]);
    assert!(staged.status.success());
    fs::write(tree.join("a.rs"), "a.rs\n2\n3\n4\nfive\n").unwrap();
    fs::write(tree.join("committed.rs"), "b.rs\n2\n3\n4\nfive\n").unwrap();
    fs::write(tree.join("only there.rs"), "new\n").unwrap();
    fs::write(tree.join("same name.rs"), "new\n").unwrap();
    let nested = fixture.git_in(&tree, &["init", "--quiet", "nested"]);
    assert!(nested.status.success());
    fixture.write("nested/a folder here", "");
    fixture.write("same name.rs", "here\n");
    fixture.commit("a file of the same name");
    let repository = fixture.open();
    let changes = worktree_detail(&repository, &tree).changes;

    let pages = changed_rows(&changes, &tree)
        .into_iter()
        .map(|(name, row)| (name, history_of(&repository, row)));

    let page = |path: &str| page_of_file(&repository, path, path);
    let expected = [
        ("a.rs", page("a.rs")),
        ("committed.rs", page("b.rs")),
        ("nested/", Destination::Nowhere),
        ("only there.rs", Destination::Nowhere),
        ("same name.rs", page("same name.rs")),
        ("staged.rs", page("c.rs")),
    ];
    let expected = expected.map(|(name, page)| (name.to_owned(), page));
    assert_eq!(pages.collect::<Vec<_>>(), expected);
}

/// The list knows the name that a file has in the last commit, so nothing is searched. Each name here
/// would lead to another file.
#[test]
fn a_changed_file_has_both_of_its_names() {
    let fixture = Fixture::new();
    fixture.write("new.rs", "another file\n");
    fixture.commit("始まり");
    fixture.git(&["mv", "new.rs", "moved.rs"]);
    fixture.commit("the name is free");
    fixture.write("old.rs", "1\n2\n3\n4\n5\n");
    fixture.write("same.rs", "1\n");
    fixture.commit("two files");
    fixture.git(&["mv", "old.rs", "new.rs"]);
    fixture.write("same.rs", "2\n");
    fixture.write("untracked.rs", "1\n");
    let repository = fixture.open();
    let rows = changed_rows(&overview(&repository).changes, repository.top_level());
    let pages = |repository: &Repository| -> Vec<_> {
        let pages = rows.iter().map(|(_, row)| row.clone());
        pages.map(|row| history_of(repository, row)).collect()
    };
    let names = [
        ("new.rs", "old.rs"),
        ("same.rs", "same.rs"),
        ("untracked.rs", "untracked.rs"),
    ];
    let expected = |repository: &Repository| {
        names.map(|(path, committed_as)| page_of_file(repository, path, committed_as))
    };

    assert_eq!(pages(&repository), expected(&repository));
    let untracked = pages(&repository).pop();
    let Some(Destination::File { commits, .. }) = untracked else {
        panic!("{untracked:?}");
    };
    assert_eq!(commits, []);

    fixture.commit("the list is older than this");
    assert_eq!(pages(&repository), expected(&repository));
}

#[test]
fn a_link_and_a_submodule_have_a_history_too() {
    let fixture = Fixture::new();
    symlink("nowhere", fixture.root().join("link")).unwrap();
    fixture.git(&["add", "link"]);
    let module = |digit: &str| format!("160000,{},module", digit.repeat(40));
    fixture.git(&["update-index", "--add", "--cacheinfo", &module("1")]);
    fixture.git(&["commit", "--quiet", "--message", "始まり"]);
    let first = fixture.sha("HEAD");
    fixture.git(&["update-index", "--cacheinfo", &module("2")]);
    fixture.git(&["commit", "--quiet", "--message", "the submodule"]);
    fixture.git(&["mv", "link", "moved"]);
    fixture.git(&["commit", "--quiet", "--message", "the link"]);
    let repository = fixture.open();
    let open = |path: &str| {
        let range = DiffRange::Commit(first.clone());
        history_of(&repository, file_row(path, None, range))
    };

    assert_eq!(
        open("module"),
        page_of_file(&repository, "module", "module")
    );
    assert_eq!(file_subjects(&repository, "module").len(), 2);
    assert_eq!(open("link"), page_of_file(&repository, "moved", "moved"));
}

/// The other branch has commits although this one has none.
#[test]
fn before_the_first_commit_only_a_file_on_disk_has_a_page() {
    let fixture = Fixture::new();
    fixture.write("garden.rs", "1\n");
    let elsewhere = fixture.commit("elsewhere");
    fixture.git(&["switch", "--quiet", "--orphan", "empty"]);
    fixture.write("garden.rs", "1\n");
    fixture.write("added.rs", "1\n");
    fixture.git(&["add", "added.rs"]);
    let repository = fixture.open();
    let rows = changed_rows(&overview(&repository).changes, repository.top_level());

    for (name, row) in &rows {
        let without_commits = Destination::File {
            file: FileName {
                path: RepoPath::new(name),
                committed_as: RepoPath::new(name),
            },
            commits: vec![],
            without: None,
        };
        assert_eq!(history_of(&repository, row.clone()), without_commits);
    }
    assert_eq!(rows.len(), 2);
    let row = file_row("garden.rs", None, DiffRange::Commit(elsewhere));
    assert_eq!(history_of(&repository, row), Destination::Nowhere);
}

/// Without the page, the name would lead to the file that has it now.
#[test]
fn a_file_whose_page_is_open_stays_there() {
    let fixture = Fixture::new();
    fixture.write("a.rs", "1\n2\n3\n");
    let first = fixture.commit("始まり");
    fixture.git(&["mv", "a.rs", "b.rs"]);
    fixture.commit("rename");
    fixture.write("a.rs", "another file\n");
    fixture.commit("the old name again");
    let page = Some(FileName {
        path: RepoPath::new("b.rs"),
        committed_as: RepoPath::new("b.rs"),
    });
    let row = file_row("a.rs", None, DiffRange::Commit(first));

    let destination = history_of(&fixture.open(), Origin { page, ..row });

    assert_eq!(destination, Destination::Here { without: None });
}

/// The lines of the diff that a row with a file opens which are written like this, such as `+    1;`.
fn line_rows(repository: &Repository, row: &Origin, written: &str) -> Vec<Origin> {
    let Ok(Answer::Diff(patch)) = repository.answer(&Query::Diff(row.target.clone())) else {
        panic!("{row:?} has no diff");
    };
    let lines = patch.hunks.iter().flat_map(|hunk| {
        let line = |index| DiffLine {
            hunk: hunk.clone(),
            index,
        };
        (0..hunk.lines.len()).map(line)
    });
    let named = lines.filter(|line| written_line(&line.hunk.lines[line.index]) == written);
    let row = |line| Origin {
        line: Some(line),
        ..row.clone()
    };
    named.map(row).collect()
}

/// As [`line_rows`], where only one line is written like this.
fn line_row(repository: &Repository, row: &Origin, written: &str) -> Origin {
    let rows = line_rows(repository, row, written);
    let [line] = <[_; 1]>::try_from(rows).unwrap_or_else(|rows| {
        panic!("{} lines are written {written:?}", rows.len());
    });
    line
}

/// The page that a line of the diff of a file leads to.
fn open_line(repository: &Repository, row: &Origin, written: &str) -> Destination {
    history_of(repository, line_row(repository, row, written))
}

/// The page of a function as it opens from the list of its file, which has one with this name.
fn page_of_function(repository: &Repository, path: &str, name: &str) -> Destination {
    page_of_seen(repository, path, &seen(repository, path, name))
}

fn page_of_seen(repository: &Repository, path: &str, seen: &SeenFunction) -> Destination {
    Destination::Function {
        file: FileName {
            path: RepoPath::new(path),
            committed_as: RepoPath::new(path),
        },
        seen: seen.clone(),
        detail: function_again(repository, path, seen).unwrap(),
    }
}

/// The same page, with the name of a function that the last commit does not have.
fn without(page: Destination, name: &str) -> Destination {
    let without = Some(name.to_owned());
    match page {
        Destination::File { file, commits, .. } => Destination::File {
            file,
            commits,
            without,
        },
        Destination::Here { .. } => Destination::Here { without },
        other => panic!("{other:?} is no page of a file"),
    }
}

/// What a function stands beside is no function here, and a function in another one counts as that.
#[test]
fn a_line_of_a_commit_leads_to_the_function_it_is_in() {
    let fixture = Fixture::new();
    let content = |comment: &str, inner: &str, last: &str| {
        format!(
            "// {comment}\nfn rake() {{\n    7;\n}}\n\nfn sweep() {{\n    fn inner() {{\n        \
             {inner};\n    }}\n    {last};\n}}\n"
        )
    };
    fixture.write("garden.rs", content("庭", "1", "2"));
    fixture.commit("始まり");
    fixture.write("garden.rs", content("garden", "one", "two"));
    let commit = fixture.commit("change");
    let repository = fixture.open();
    let row = file_row("garden.rs", None, DiffRange::Commit(commit));
    let open = |line: &str| open_line(&repository, &row, line);
    let page = |name: &str| page_of_function(&repository, "garden.rs", name);

    for line in [
        "+        one;",
        "-        1;",
        "+    two;",
        " fn sweep() {",
        "     fn inner() {",
    ] {
        assert_eq!(open(line), page("sweep"), "{line}");
    }
    assert_eq!(open("     7;"), page("rake"));
    let file = page_of_file(&repository, "garden.rs", "garden.rs");
    for line in ["+// garden", "-// 庭", " "] {
        assert_eq!(open(line), file, "{line}");
    }
}

#[test]
fn a_line_of_a_function_that_is_gone_leads_to_the_file_and_names_the_function() {
    let fixture = Fixture::new();
    fixture.write("garden.rs", source(&[RAKE, ("sweep", &["1"]), WATER]));
    let first = fixture.commit("始まり");
    fixture.write("garden.rs", source(&[RAKE, WATER]));
    let commit = fixture.commit("delete");
    let repository = fixture.open();
    let file = || page_of_file(&repository, "garden.rs", "garden.rs");

    let row = file_row("garden.rs", None, DiffRange::Commit(commit));
    let gone = open_line(&repository, &row, "-    1;");
    assert_eq!(gone, without(file(), "sweep"));
    let row = file_row("garden.rs", None, DiffRange::Commit(first));
    let gone = open_line(&repository, &row, "+    1;");
    assert_eq!(gone, without(file(), "sweep"));

    fixture.git(&["rm", "--quiet", "garden.rs"]);
    fixture.commit("delete the file");
    let gone = open_line(&repository, &row, "+    1;");
    assert_eq!(gone, without(file(), "sweep"));
}

/// The number of the line in the commit is that of another function by now.
#[test]
fn a_line_of_an_older_commit_leads_to_what_its_function_is_now() {
    let sweep: (&str, &[&str]) = ("sweep", &["1", "2", "3", "4"]);
    let changed: (&str, &[&str]) = ("sweep", &["1", "2", "3", "four"]);
    let renamed: (&str, &[&str]) = ("brush", &["1", "2", "3", "4"]);
    let another = "impl Broom {\n    fn sweep() {\n        6;\n    }\n}\n\n".to_owned();
    let fixture = Fixture::new();
    fixture.write("garden.rs", source(&[sweep]));
    let first = fixture.commit("始まり");
    let repository = fixture.open();
    let row = file_row("garden.rs", None, DiffRange::Commit(first));

    for (path, content, index) in [
        ("garden.rs", source(&[RAKE, WATER, changed]), 2),
        ("garden.rs", another.clone() + &source(&[sweep]), 1),
        ("garden.rs", source(&[RAKE, renamed]), 1),
        ("庭.rs", another + &source(&[RAKE, changed]), 2),
    ] {
        if !fixture.root().join(path).exists() {
            fixture.git(&["mv", "garden.rs", path]);
            fixture.commit("rename");
        }
        fixture.write(path, &content);
        fixture.commit("change");

        let page = open_line(&repository, &row, "+    2;");

        let function = &functions(&repository, path)[index];
        let expected = page_of_seen(&repository, path, function);
        assert_eq!(page, expected, "{content}");
    }
}

/// In the second parent of the merge, and in the file with the new name, another function has the number
/// of the line.
#[test]
fn a_removed_line_is_looked_up_in_what_the_diff_compares_with() {
    let fixture = Fixture::new();
    let sweep = |line| ("sweep", [line, "2", "3", "4"]);
    let commit = |functions: &[(&str, &[&str])], message: &str| {
        fixture.write("garden.rs", source(functions));
        fixture.commit(message)
    };
    commit(&[RAKE, ("sweep", &sweep("1").1)], "始まり");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    commit(&[("sweep", &sweep("side").1)], "side");
    fixture.git(&["switch", "--quiet", "main"]);
    commit(&[WATER, RAKE, ("sweep", &sweep("main").1)], "main");
    let merge = fixture.git_in(&fixture.root(), &["merge", "side"]);
    assert!(!merge.status.success());
    let merge = commit(&[WATER, RAKE, ("sweep", &sweep("both").1)], "merge");
    let repository = fixture.open();
    let row = file_row("garden.rs", None, DiffRange::Commit(merge.clone()));
    let page = open_line(&repository, &row, "-    main;");
    assert_eq!(page, page_of_function(&repository, "garden.rs", "sweep"));

    fixture.git(&["mv", "garden.rs", "庭.rs"]);
    fixture.write("庭.rs", source(&[("sweep", &sweep("new").1), WATER, RAKE]));
    let rename = fixture.commit("rename");
    let page = page_of_function(&repository, "庭.rs", "sweep");
    for range in [
        DiffRange::Commit(rename.clone()),
        DiffRange::Between {
            old: merge,
            new: rename,
        },
    ] {
        let row = file_row("庭.rs", Some("garden.rs"), range);
        for line in ["-    both;", "+    new;"] {
            assert_eq!(open_line(&repository, &row, line), page, "{line}");
        }
    }
}

#[test]
fn a_line_of_any_file_leads_to_its_history() {
    let fixture = Fixture::new();
    fixture.write("縁側/庭 の\n池.py", "def 掃く(庭):\n    return 1\n");
    fixture.write("notes.txt", "fn sweep() {\n    1;\n}\n");
    fixture.write("empty.rs", "");
    let commit = fixture.commit("始まり");
    let repository = fixture.open();
    let open = |path: &str, line: &str| {
        let row = file_row(path, None, DiffRange::Commit(commit.clone()));
        open_line(&repository, &row, line)
    };

    let pond = "縁側/庭 の\n池.py";
    let page = page_of_function(&repository, pond, "掃く");
    assert_eq!(open(pond, "+    return 1"), page);
    let notes = page_of_file(&repository, "notes.txt", "notes.txt");
    assert_eq!(open("notes.txt", "+    1;"), notes);
}

/// Every line of such a diff is about the function, also one that was removed above it.
#[test]
fn a_line_in_the_diff_of_a_function_leads_to_that_function() {
    let fixture = Fixture::new();
    fixture.write("garden.rs", source(&[("sweep", &["1", "2", "3"])]));
    fixture.commit("始まり");
    fixture.write("garden.rs", source(&[RAKE, ("sweep", &["1", "2", "3"])]));
    fixture.commit("move");
    let repository = fixture.open();
    let detail = function(&repository, "garden.rs", "sweep");
    let found = &detail.commits[0];
    let range = DiffRange::Function {
        tip: detail.tip.clone(),
        lines: detail.function.lines.clone(),
        commit: found.commit.sha.clone(),
        nth: found.nth,
        own_lines: found.own_lines.clone(),
    };

    let page = open_line(&repository, &file_row("garden.rs", None, range), "+    1;");

    assert_eq!(page, page_of_function(&repository, "garden.rs", "sweep"));
}

/// The file was a.rs when the first commit was made. Another one has that name now.
#[test]
fn a_line_leads_to_a_function_of_the_file_whose_page_is_open() {
    let fixture = Fixture::new();
    fixture.write("a.rs", source(&[RAKE, ("sweep", &["1"]), WATER]));
    let first = fixture.commit("始まり");
    fixture.git(&["mv", "a.rs", "b.rs"]);
    fixture.write("b.rs", source(&[WATER, RAKE]));
    fixture.commit("rename");
    fixture.write("a.rs", source(&[RAKE, ("sweep", &["1"])]));
    fixture.commit("the old name again");
    let repository = fixture.open();
    let row = Origin {
        page: Some(FileName {
            path: RepoPath::new("b.rs"),
            committed_as: RepoPath::new("b.rs"),
        }),
        ..file_row("a.rs", None, DiffRange::Commit(first))
    };

    assert_eq!(
        open_line(&repository, &row, "+    7;"),
        page_of_function(&repository, "b.rs", "rake")
    );
    let here = || Destination::Here { without: None };
    assert_eq!(
        open_line(&repository, &row, "+    1;"),
        without(here(), "sweep")
    );
    let between = line_rows(&repository, &row, "+").remove(0);
    assert_eq!(history_of(&repository, between), here());
}

/// The last commit has the function on other lines, or not at all.
#[test]
fn an_added_line_that_is_not_committed_leads_to_the_function_it_is_in_on_disk() {
    let fixture = Fixture::new();
    let sweep = ("sweep", &["1", "2"][..]);
    fixture.write("garden.rs", source(&[RAKE, sweep]));
    fixture.commit("始まり");
    let sweep = ("sweep", &["1", "2", "3"][..]);
    let on_disk = source(&[RAKE, ("brush", &["a", "b"]), WATER, sweep]);
    fixture.write("garden.rs", on_disk + "// 庭\n");
    fixture.write("untracked.rs", source(&[sweep]));
    let repository = fixture.open();

    let row = file_row("garden.rs", None, uncommitted(&repository));
    let file = || page_of_file(&repository, "garden.rs", "garden.rs");
    assert_eq!(
        open_line(&repository, &row, "+    3;"),
        page_of_function(&repository, "garden.rs", "sweep")
    );
    assert_eq!(
        open_line(&repository, &row, "+    a;"),
        without(file(), "brush")
    );
    assert_eq!(open_line(&repository, &row, "+// 庭"), file());

    let row = file_row("untracked.rs", None, untracked(&repository));
    assert_eq!(
        open_line(&repository, &row, "+    3;"),
        without(
            page_of_file(&repository, "untracked.rs", "untracked.rs"),
            "sweep"
        )
    );
}

/// On disk the function has another name and mostly other lines, so from there nobody would find it. In
/// the last commit its lines are where the diff has them on its old side.
#[test]
fn a_line_that_was_there_before_leads_to_the_function_it_was_in() {
    let fixture = Fixture::new();
    let sweep = ("sweep", &["1", "2", "3", "4"][..]);
    fixture.write("garden.rs", source(&[RAKE, WATER, sweep]));
    fixture.commit("始まり");
    let brush = ("brush", &["one", "two", "3", "four", "five"][..]);
    fixture.write("garden.rs", source(&[brush, RAKE, WATER]));
    let repository = fixture.open();
    let page = page_of_function(&repository, "garden.rs", "sweep");

    let row = file_row("garden.rs", None, uncommitted(&repository));
    assert_eq!(open_line(&repository, &row, "-    2;"), page);

    fixture.write("garden.rs", source(&[RAKE, WATER, brush]));
    for line in ["-    2;", "     3;"] {
        assert_eq!(open_line(&repository, &row, line), page, "{line}");
    }

    fixture.git(&["mv", "garden.rs", "庭.rs"]);
    let row = file_row("庭.rs", Some("garden.rs"), uncommitted(&repository));
    let Destination::Function { seen, detail, .. } = page else {
        panic!("{page:?}");
    };
    let page = Destination::Function {
        file: FileName {
            path: RepoPath::new("庭.rs"),
            committed_as: RepoPath::new("garden.rs"),
        },
        seen,
        detail,
    };
    for line in ["-    2;", "     3;"] {
        assert_eq!(open_line(&repository, &row, line), page, "{line}");
    }
}

/// The function is on other lines in each work tree, in the last commit and on disk.
#[test]
fn a_line_of_another_work_tree_leads_to_the_function_here() {
    let fixture = Fixture::new();
    let sweep = |third| source(&[("sweep", &["1", "2", third, "4"])]);
    fixture.write("garden.rs", sweep("3"));
    fixture.commit("始まり");
    let tree = add_worktree(&fixture, "tree", &["-b", "作業"]);
    let above = |name| source(&[(name, &["5", "6", "7", "8", "9"])]) + "\n";
    fs::write(tree.join("garden.rs"), above("brush") + &sweep("3")).unwrap();
    commit_in(&fixture, &tree, "there");
    let on_disk = above("brush") + &above("trim") + &sweep("three");
    fs::write(tree.join("garden.rs"), on_disk).unwrap();
    fs::write(tree.join("new.rs"), sweep("3")).unwrap();
    fixture.write("garden.rs", source(&[RAKE, WATER]) + "\n" + &sweep("3"));
    fixture.commit("here");
    let repository = fixture.open();

    let row = |path, range| file_row(path, None, range);
    let work_tree = tree.clone();
    let changed = row("garden.rs", DiffRange::Uncommitted { work_tree });
    let page = page_of_function(&repository, "garden.rs", "sweep");
    for line in ["-    3;", "+    three;", "     2;"] {
        assert_eq!(open_line(&repository, &changed, line), page, "{line}");
    }
    let new = row("new.rs", DiffRange::Untracked { work_tree: tree });
    assert_eq!(
        open_line(&repository, &new, "+    3;"),
        Destination::Nowhere
    );
}

/// A person looks at the diff while somebody commits just this change. In the new commit the old numbers
/// are those of other functions, and the numbers on disk are still right.
#[test]
fn a_line_is_found_after_the_change_was_committed() {
    let fixture = Fixture::new();
    let sweep = |third| ("sweep", ["1", "2", third, "4"]);
    fixture.write("garden.rs", source(&[("sweep", &sweep("3").1), RAKE]));
    fixture.commit("始まり");
    let changed = source(&[WATER, ("sweep", &sweep("three").1), RAKE]);
    fixture.write("garden.rs", changed);
    let repository = fixture.open();
    let row = file_row("garden.rs", None, uncommitted(&repository));
    let line = |written| line_row(&repository, &row, written);
    let [added, unchanged, removed] = ["+    three;", "     2;", "-    3;"].map(line);

    fixture.commit("change");

    let page = page_of_function(&repository, "garden.rs", "sweep");
    assert_eq!(history_of(&repository, added), page);
    assert_eq!(history_of(&repository, unchanged), page);
    assert_eq!(
        history_of(&repository, removed),
        page_of_file(&repository, "garden.rs", "garden.rs")
    );
}

/// The selected line reads the same in the other function, so only the lines around it can tell.
#[test]
fn a_line_that_is_no_longer_on_disk_is_in_no_function() {
    let fixture = Fixture::new();
    fixture.write("garden.rs", source(&[RAKE]));
    fixture.commit("始まり");
    let prune = ("prune", &["1", "2"][..]);
    fixture.write("garden.rs", source(&[RAKE, prune]));
    fixture.write("untracked.rs", source(&[prune]));
    let repository = fixture.open();
    let changed = file_row("garden.rs", None, uncommitted(&repository));
    let new = file_row("untracked.rs", None, untracked(&repository));
    let lines = [("garden.rs", changed), ("untracked.rs", new)].map(|(path, row)| {
        let [text, end] = ["+    2;", "+}"].map(|line| line_row(&repository, &row, line));
        (path, text, end)
    });

    let trim = ("trim", &["a", "b"][..]);
    fixture.write("garden.rs", source(&[RAKE, trim]));
    fixture.write("untracked.rs", source(&[trim]));

    for (path, text, end) in lines {
        let file = page_of_file(&repository, path, path);
        assert_eq!(history_of(&repository, text), file, "{path}");
        assert_eq!(history_of(&repository, end), file, "{path}");
    }
}

/// The commit does not have the old name any more, so only the disk has the unchanged line.
#[test]
fn a_line_is_found_after_the_rename_of_its_file_was_committed() {
    let fixture = Fixture::new();
    fixture.write("old.rs", source(&[RAKE, WATER, ("sweep", &["1", "2"])]));
    fixture.commit("始まり");
    fixture.git(&["mv", "old.rs", "new.rs"]);
    let changed = ("sweep", &["0", "1", "2"][..]);
    fixture.write("new.rs", source(&[RAKE, WATER, changed]));
    let repository = fixture.open();
    let row = file_row("new.rs", Some("old.rs"), uncommitted(&repository));
    let lines = ["+    0;", "     1;"].map(|line| line_row(&repository, &row, line));

    fixture.commit("rename");

    let page = page_of_function(&repository, "new.rs", "sweep");
    let Destination::Function { seen, detail, .. } = page else {
        panic!("{page:?}");
    };
    for line in lines {
        let page = Destination::Function {
            file: FileName {
                path: RepoPath::new("new.rs"),
                committed_as: RepoPath::new("old.rs"),
            },
            seen: seen.clone(),
            detail: detail.clone(),
        };
        assert_eq!(history_of(&repository, line), page);
    }
}

/// git takes the returns away before it compares if it is told to, and hiroen reads the file as it is.
#[test]
fn a_line_on_disk_is_found_with_any_line_ending_and_without_the_last_one() {
    for (autocrlf, committed_end) in [("input", "\n"), ("false", "\r\n")] {
        let fixture = Fixture::new();
        fixture.git(&["config", "core.autocrlf", autocrlf]);
        let sweep = |lines| source(&[RAKE, ("sweep", lines)]);
        let content = sweep(&["1", "2"]).replace('\n', committed_end);
        fixture.write("garden.rs", content);
        fixture.commit("始まり");
        let content = sweep(&["1", "2", "3"]).replace('\n', "\r\n");
        fixture.write("garden.rs", content.trim_end());
        let repository = fixture.open();
        let row = file_row("garden.rs", None, uncommitted(&repository));

        let page = open_line(&repository, &row, "+    3;");

        let expected = page_of_function(&repository, "garden.rs", "sweep");
        assert_eq!(page, expected, "{autocrlf}");
    }
}

/// The diff counts the lines that the filter leaves, so its numbers are not those on disk. There another
/// line of a function has the number.
#[test]
fn a_line_that_a_filter_has_moved_is_in_no_function() {
    let fixture = Fixture::new();
    fixture.write(".gitattributes", "*.rs filter=notes\n");
    fixture.git(&["config", "filter.notes.clean", "sed '/note/d'"]);
    fixture.write("garden.rs", source(&[RAKE, WATER]));
    fixture.commit("始まり");
    let notes = "// note\n".repeat(2);
    let changed = ("water", &["4", "5", "5.5", "6"][..]);
    fixture.write("garden.rs", notes + &source(&[RAKE, changed]));
    let repository = fixture.open();
    let row = file_row("garden.rs", None, uncommitted(&repository));

    let page = open_line(&repository, &row, "+    5.5;");

    assert_eq!(page, page_of_file(&repository, "garden.rs", "garden.rs"));
}

/// Whatever takes the place of the file, its content would still have the line.
#[test]
fn no_function_is_looked_for_where_no_ordinary_file_is() {
    let fixture = Fixture::new();
    let root = fixture.root();
    let on_disk = source(&[("sweep", &["1", "2"])]);
    fixture.write("room/garden.rs", source(&[("sweep", &["1"])]));
    fixture.commit("始まり");
    fixture.write("room/garden.rs", &on_disk);
    fixture.write("copy.rs", &on_disk);
    let repository = fixture.open();
    let row = file_row("room/garden.rs", None, uncommitted(&repository));
    let line = line_row(&repository, &row, "+    2;");
    let page = || page_of_file(&repository, "room/garden.rs", "room/garden.rs");
    let place = root.join("room/garden.rs");
    let assert_none = |what: &str| {
        assert_eq!(history_of(&repository, line.clone()), page(), "{what}");
    };

    fs::write(&place, on_disk.clone() + &"// 庭\n".repeat(80_000)).unwrap();
    assert_none("a long file");
    fs::remove_file(&place).unwrap();
    assert_none("nothing");
    symlink(root.join("copy.rs"), &place).unwrap();
    assert_none("a link");
    fs::remove_file(&place).unwrap();
    fs::create_dir(&place).unwrap();
    assert_none("a folder");
    fs::remove_dir_all(root.join("room")).unwrap();
    fixture.write("room", "");
    assert_none("a file where the folder was");

    fs::remove_file(root.join("room")).unwrap();
    fixture.write("room/garden.rs", &on_disk);
    fs::set_permissions(&place, PermissionsExt::from_mode(0o000)).unwrap();
    assert_eq!(
        repository.answer(&Query::HistoryOf(line.into())),
        Err(GitError::Unreadable {
            path: RepoPath::new("room/garden.rs"),
            reason: "Permission denied (os error 13)".to_owned()
        })
    );
}

/// The other work tree looks at the file of a branch without a commit, and the file here has one.
#[test]
fn a_line_before_the_first_commit_is_in_its_function_on_disk() {
    let fixture = Fixture::new();
    let sweep = ("sweep", &["1", "2"][..]);
    fixture.write("garden.rs", source(&[sweep]));
    fixture.git(&["add", "garden.rs"]);
    let repository = fixture.open();
    let row = file_row("garden.rs", None, uncommitted(&repository));
    let page = open_line(&repository, &row, "+    2;");
    let file = page_of_file(&repository, "garden.rs", "garden.rs");
    assert_eq!(page, without(file, "sweep"));

    fixture.commit("始まり");
    let tree = add_worktree(&fixture, "tree", &["--orphan", "-b", "pages"]);
    fs::write(tree.join("garden.rs"), source(&[RAKE, sweep])).unwrap();
    let added = fixture.git_in(&tree, &["add", "garden.rs"]);
    assert!(added.status.success());
    let range = DiffRange::Uncommitted { work_tree: tree };
    let row = file_row("garden.rs", None, range);
    let page = open_line(&repository, &row, "+    2;");
    assert_eq!(page, page_of_function(&repository, "garden.rs", "sweep"));
}

#[test]
fn compares_a_root_commit_with_nothing_and_a_merge_with_its_first_parent() {
    let fixture = Fixture::new();
    // Hides the files of a root commit from `git show`.
    fixture.git(&["config", "log.showRoot", "false"]);
    fixture.write("文書/一.md", "1\n2\n3\n");
    let root = fixture.commit("始まり\n\n本文の一行目\n\n  二つ目の段落\n");
    fixture.git(&["switch", "--quiet", "--create", "side"]);
    fixture.git(&["mv", "文書/一.md", "文書/二.md"]);
    fixture.write("side", "side\n");
    let side = fixture.commit("side");
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.write("main", "main\n");
    fixture.commit("main");
    fixture.git(&["merge", "--quiet", "side", "--message", "merge"]);
    let merge = fixture.sha("HEAD");
    let empty = fixture.commit("nothing");
    let repository = fixture.open();
    let commits = history(&repository);
    let commit = |sha: &Sha| {
        let found = commits.iter().find(|commit| commit.sha == *sha);
        found.unwrap().clone()
    };
    let moved = ChangedFile {
        old_path: Some(RepoPath::new("文書/一.md")),
        ..change(ChangeKind::Renamed, "文書/二.md", lines(0, 0))
    };
    let added = change(ChangeKind::Added, "side", lines(1, 0));

    assert_eq!(
        commit_detail(&repository, &root),
        CommitDetail {
            commit: Commit {
                body: "本文の一行目\n\n  二つ目の段落".to_owned(),
                ..commit(&root)
            },
            files: vec![change(ChangeKind::Added, "文書/一.md", lines(3, 0))],
        }
    );
    for sha in [&side, &merge] {
        assert_eq!(
            commit_detail(&repository, sha),
            CommitDetail {
                commit: commit(sha),
                files: vec![added.clone(), moved.clone()],
            }
        );
    }
    assert_eq!(commit_detail(&repository, &empty).files, []);

    let first_file = change(ChangeKind::Added, "文書/一.md", lines(3, 0));
    let patch = |file, sha: &Sha| diff(&repository, file, DiffRange::Commit(sha.clone()));
    assert_eq!(written(&patch(&first_file, &root)), ["+1", "+2", "+3"]);
    assert_eq!(written(&patch(&added, &merge)), ["+side"]);
    assert_eq!(
        patch(&moved, &merge).notes,
        [
            "similarity index 100%",
            "rename from 文書/一.md",
            "rename to 文書/二.md"
        ]
    );
}

#[test]
fn shows_messages_in_any_encoding() {
    let fixture = Fixture::new();
    let message = fixture.outside().join("message");
    let message_file = format!("--file={}", message.display());
    fs::write(&message, b"caf\xe9\n\nna\xefve\n").unwrap();
    fixture.git(&[
        "-c",
        "i18n.commitEncoding=ISO-8859-1",
        "commit",
        "--quiet",
        "--allow-empty",
        &message_file,
    ]);
    // `git commit` would repair the message.
    let mut object = fixture.git(&["cat-file", "commit", "HEAD"]).into_bytes();
    let headers = String::from_utf8_lossy(&object).find("encoding").unwrap();
    object.truncate(headers);
    object.extend(b"\ncaf\xe9\n\nna\xefve\n");
    fs::write(&message, object).unwrap();
    let path = message.to_str().unwrap();
    let broken = fixture.git(&["hash-object", "-t", "commit", "-w", path]);
    fixture.git(&["config", "i18n.logOutputEncoding", "ISO-8859-1"]);
    let repository = fixture.open();

    let declared = commit_detail(&repository, &fixture.sha("HEAD"));
    let undeclared = commit_detail(&repository, &Sha::new(broken.trim_end()));

    assert_eq!(declared.commit.subject, "café");
    assert_eq!(declared.commit.body, "naïve");
    assert_eq!(undeclared.commit.subject, "caf\u{fffd}");
    assert_eq!(undeclared.commit.body, "na\u{fffd}ve");
}

#[test]
fn shows_what_a_diverged_branch_has_that_the_base_does_not() {
    let fixture = Fixture::new();
    fixture.write("shared", "1\n");
    fixture.commit("始まり");
    let fork = fixture.commit("fork");
    fixture.git(&["branch", "merged"]);
    fixture.git(&["switch", "--quiet", "--create", "機能"]);
    fixture.write("feature", "1\n");
    fixture.commit("一");
    fixture.write("shared", "1\n2\n");
    fixture.commit("二");
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.write("only-in-main", "");
    let main = fixture.commit("main");
    let repository = fixture.open();
    let branch = |name: &str| {
        let branches = overview(&repository).branches;
        branches.into_iter().find(|b| b.name == name).unwrap()
    };

    let feature = branch_detail(&repository, "機能");
    let listed = branch("機能");
    assert_eq!(feature.name, listed.name);
    let lineage = feature.lineage;
    assert_eq!(lineage.standing, listed.standing);
    assert_eq!(lineage.base, Some("main".to_owned()));
    assert_eq!(subjects(&lineage.commits), ["二", "一"]);
    let last = &lineage.commits[0];
    assert_eq!(
        (&last.sha, last.time, &last.subject),
        (&listed.tip, listed.time, &listed.subject)
    );
    assert_eq!(last.refs, [RefLabel::Local("機能".to_owned())]);
    let since_base = lineage.since_base.unwrap();
    assert_eq!(
        since_base,
        SinceBase {
            merge_base: fork.clone(),
            tip: listed.tip.clone(),
            files: vec![
                change(ChangeKind::Added, "feature", lines(1, 0)),
                change(ChangeKind::Modified, "shared", lines(1, 0)),
            ],
        }
    );
    let range = DiffRange::Between {
        old: fork,
        new: listed.tip,
    };
    assert_eq!(
        written(&diff(&repository, &since_base.files[1], range)),
        [" 1", "+2"]
    );

    let merged = branch_detail(&repository, "merged").lineage;
    assert_eq!(merged.standing, Standing::Merged);
    assert_eq!(subjects(&merged.commits), ["fork", "始まり"]);
    assert_eq!(merged.since_base, None);

    let base = branch_detail(&repository, "main").lineage;
    assert_eq!(base.commits[0].sha, main);
    assert_eq!(base.standing, Standing::Base);
    assert_eq!(subjects(&base.commits), ["main", "fork", "始まり"]);
}

#[test]
fn shows_a_branch_that_shares_no_commit_with_the_base() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.git(&["switch", "--quiet", "--orphan", "pages"]);
    fixture.commit("pages");

    let pages = branch_detail(&fixture.open(), "pages").lineage;

    assert_eq!(subjects(&pages.commits), ["pages"]);
    assert_eq!(pages.since_base, None);
}

#[test]
fn shows_the_whole_history_of_a_branch_without_a_base() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.git(&["branch", "--move", "trunk"]);
    let repository = fixture.open();

    let trunk = branch_detail(&repository, "trunk").lineage;
    assert_eq!(trunk.standing, Standing::NoBase);
    assert_eq!(trunk.base, None);
    assert_eq!(subjects(&trunk.commits), ["始まり"]);

    assert_eq!(
        repository.answer(&Query::Branch("main".to_owned())),
        Err(GitError::NoSuchBranch("main".to_owned()))
    );
}

/// Adds a worktree beside the repository and returns its path.
fn add_worktree(fixture: &Fixture, name: &str, options: &[&str]) -> PathBuf {
    let path = format!("../{name}");
    let add = ["worktree", "add", "--quiet"];
    fixture.git(&[&add, options, &[path.as_str()]].concat());
    fixture.outside().join(name)
}

#[test]
fn shows_a_worktree_without_a_commit() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    let new = add_worktree(&fixture, "new", &["--orphan", "-b", "pages"]);

    assert_eq!(
        worktree_detail(&fixture.open(), &new),
        WorktreeDetail {
            path: new,
            branch: Some("pages".to_owned()),
            changes: vec![],
            lineage: Lineage {
                standing: Standing::NoBase,
                base: Some("main".to_owned()),
                commits: vec![],
                since_base: None,
            },
        }
    );
}

/// Commits everything in a work tree beside the repository.
fn commit_in(fixture: &Fixture, tree: &Path, message: &str) -> Sha {
    for arguments in [
        &["add", "--all"][..],
        &["commit", "--quiet", "--allow-empty", "--message", message],
    ] {
        assert!(fixture.git_in(tree, arguments).status.success());
    }
    let head = fixture.git_in(tree, &["rev-parse", "HEAD"]).stdout;
    Sha::new(String::from_utf8(head).unwrap().trim_end())
}

#[test]
fn shows_the_changes_of_a_diverged_worktree_and_what_it_has_that_the_base_does_not() {
    let fixture = Fixture::new();
    fixture.write("shared", "1\n2\n3\n");
    let fork = fixture.commit("始まり");
    let tree = add_worktree(&fixture, "作業 木", &["-b", "作業"]);
    fs::write(tree.join("shared"), "0\n1\n2\n3\n").unwrap();
    let tip = commit_in(&fixture, &tree, "一");
    fs::write(tree.join("shared"), "0\n1\n2\n3\n4\n5\n").unwrap();
    fs::write(tree.join("staged"), "staged\n").unwrap();
    assert!(fixture.git_in(&tree, &["add", "staged"]).status.success());
    fs::write(tree.join("new"), "new\n").unwrap();
    fixture.write("only-in-main", "");
    fixture.commit("main");
    fixture.write("shared", "changed in main\n");
    let repository = fixture.open();

    let detail = worktree_detail(&repository, &tree);

    assert_eq!(detail.path, tree);
    assert_eq!(detail.branch.as_deref(), Some("作業"));
    assert_eq!(
        detail.changes,
        [
            change(ChangeKind::Modified, "shared", lines(2, 0)),
            staged(change(ChangeKind::Added, "staged", lines(1, 0))),
            change(ChangeKind::Untracked, "new", lines(1, 0)),
        ]
    );
    let divergence = Divergence {
        ahead: 1,
        behind: 1,
    };
    assert_eq!(detail.lineage.standing, Standing::Diverged(divergence));
    assert_eq!(subjects(&detail.lineage.commits), ["一"]);
    assert_eq!(
        detail.lineage.since_base,
        Some(SinceBase {
            merge_base: fork,
            tip,
            files: vec![change(ChangeKind::Modified, "shared", lines(1, 0))],
        })
    );
    assert_eq!(
        detail.lineage,
        branch_detail(&repository, "作業").lineage,
        "the same as on the page of its branch"
    );
}

#[test]
fn shows_the_worktree_it_was_opened_in_like_any_other() {
    let fixture = Fixture::new();
    fixture.write("file", "1\n");
    fixture.commit("始まり");
    let here = add_worktree(&fixture, "here", &["-b", "作業"]);
    commit_in(&fixture, &here, "一");
    fs::write(here.join("file"), "2\n").unwrap();
    fs::write(here.join("new"), "").unwrap();
    let repository = Repository::discover(&here).unwrap();
    let overview = overview(&repository);
    assert!(overview.worktrees[0].current);

    let detail = worktree_detail(&repository, &overview.worktrees[0].path);

    assert_eq!(
        detail.changes,
        [
            change(ChangeKind::Modified, "file", lines(1, 1)),
            change(ChangeKind::Untracked, "new", lines(0, 0)),
        ]
    );
    assert_eq!(detail.changes, overview.changes);
    assert_eq!(detail.branch.as_deref(), Some("作業"));
    assert_eq!(subjects(&detail.lineage.commits), ["一"]);
}

#[test]
fn shows_the_whole_history_of_the_worktree_that_holds_the_base() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    let elsewhere = add_worktree(&fixture, "elsewhere", &["-b", "作業"]);
    commit_in(&fixture, &elsewhere, "elsewhere");
    fixture.commit("main");
    fixture.write("new", "1\n");
    let repository = Repository::discover(&elsewhere).unwrap();

    let detail = worktree_detail(&repository, &fixture.root());

    assert_eq!(detail.branch.as_deref(), Some("main"));
    assert_eq!(
        detail.changes,
        [change(ChangeKind::Untracked, "new", lines(1, 0))]
    );
    assert_eq!(detail.lineage.standing, Standing::Base);
    assert_eq!(subjects(&detail.lineage.commits), ["main", "始まり"]);
    assert_eq!(detail.lineage.since_base, None);
}

#[test]
fn shows_the_whole_history_of_a_merged_worktree() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    let done = add_worktree(&fixture, "done", &["-b", "済み"]);
    commit_in(&fixture, &done, "done");
    fixture.git(&["merge", "--quiet", "済み"]);
    fixture.commit("main");

    let detail = worktree_detail(&fixture.open(), &done);

    assert_eq!(detail.branch.as_deref(), Some("済み"));
    assert_eq!(detail.lineage.standing, Standing::Merged);
    assert_eq!(detail.lineage.base.as_deref(), Some("main"));
    assert_eq!(subjects(&detail.lineage.commits), ["done", "始まり"]);
    assert_eq!(detail.lineage.since_base, None);
}

#[test]
fn shows_a_worktree_without_changes_although_the_one_it_is_asked_from_has_some() {
    let fixture = Fixture::new();
    let fork = fixture.commit("始まり");
    let clean = add_worktree(&fixture, "clean", &["-b", "作業"]);
    fs::write(clean.join("file"), "1\n").unwrap();
    let tip = commit_in(&fixture, &clean, "一");
    fixture.write("file", "changed in main\n");

    let detail = worktree_detail(&fixture.open(), &clean);

    assert_eq!(detail.changes, []);
    let divergence = Divergence {
        ahead: 1,
        behind: 0,
    };
    assert_eq!(detail.lineage.standing, Standing::Diverged(divergence));
    assert_eq!(subjects(&detail.lineage.commits), ["一"]);
    assert_eq!(
        detail.lineage.since_base,
        Some(SinceBase {
            merge_base: fork,
            tip,
            files: vec![change(ChangeKind::Added, "file", lines(1, 0))],
        })
    );
}

#[test]
fn shows_what_led_to_the_commit_of_a_detached_worktree() {
    let fixture = Fixture::new();
    let fork = fixture.commit("始まり");
    let detached = add_worktree(&fixture, "detached", &["--detach"]);
    fixture.commit("main");
    let repository = fixture.open();

    let on_the_base = worktree_detail(&repository, &detached);
    assert_eq!(on_the_base.branch, None);
    assert_eq!(on_the_base.lineage.standing, Standing::Merged);
    assert_eq!(subjects(&on_the_base.lineage.commits), ["始まり"]);

    fs::write(detached.join("file"), "1\n").unwrap();
    let tip = commit_in(&fixture, &detached, "一");
    let lineage = worktree_detail(&repository, &detached).lineage;
    let divergence = Divergence {
        ahead: 1,
        behind: 1,
    };
    assert_eq!(lineage.standing, Standing::Diverged(divergence));
    assert_eq!(lineage.base.as_deref(), Some("main"));
    assert_eq!(subjects(&lineage.commits), ["一"]);
    assert_eq!(
        lineage.since_base,
        Some(SinceBase {
            merge_base: fork,
            tip,
            files: vec![change(ChangeKind::Added, "file", lines(1, 0))],
        })
    );
}

#[test]
fn says_that_the_folder_of_a_worktree_is_gone() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    let gone = add_worktree(&fixture, "gone", &["-b", "作業"]);
    let hollow = add_worktree(&fixture, "hollow", &["-b", "抜け殻"]);
    let repository = fixture.open();
    fs::remove_dir_all(&gone).unwrap();
    fs::remove_file(hollow.join(".git")).unwrap();

    let [_, listed @ ..] = &overview(&repository).worktrees[..] else {
        panic!("no worktree is listed");
    };
    let listed: Vec<_> = listed
        .iter()
        .map(|tree| (&tree.path, &tree.state))
        .collect();
    assert_eq!(
        listed,
        [
            (&gone, &WorktreeState::Missing),
            (&hollow, &WorktreeState::Missing)
        ]
    );
    let answer = repository.answer(&Query::Worktree(gone));
    let Err(GitError::Failed { message, .. }) = answer else {
        panic!("a folder that is gone was read: {answer:#?}");
    };
    assert!(message.contains("No such file or directory"), "{message}");
}

/// `git worktree list` notices the missing `.git` file, but not of a locked worktree.
#[test]
fn does_not_answer_for_the_repository_around_another_worktree_that_lost_its_own() {
    let fixture = Fixture::new();
    fixture.write("file", "1\n");
    fixture.commit("始まり");
    fixture.git(&["worktree", "add", "--quiet", "--lock", ".trees/x"]);
    fixture.write("file", "changed around it\n");
    let nested = fixture.root().join(".trees/x");
    let repository = fixture.open();
    assert_eq!(worktree_detail(&repository, &nested).changes, []);
    fs::remove_file(nested.join(".git")).unwrap();

    let diff = Query::Diff(DiffTarget {
        path: RepoPath::new("file"),
        old_path: None,
        range: DiffRange::Uncommitted {
            work_tree: nested.clone(),
        },
    });
    for query in [Query::Worktree(nested), diff] {
        let answer = repository.answer(&query);
        let Err(GitError::Failed { message, .. }) = answer else {
            panic!("the repository around it was read: {answer:#?}");
        };
        assert!(message.contains("not a git repository"), "{message}");
    }
    let listed = &overview(&repository).worktrees[1].state;
    let WorktreeState::Failed(reason) = listed else {
        panic!("the repository around it was read: {listed:?}");
    };
    assert!(reason.contains("not a git repository"), "{reason}");
}

#[test]
fn reads_a_diff_in_the_work_tree_it_names() {
    let fixture = Fixture::new();
    fixture.write("file", "1\n");
    fixture.commit("始まり");
    let tree = add_worktree(&fixture, "tree", &["-b", "作業"]);
    fs::write(tree.join("file"), "1\n2\n").unwrap();
    commit_in(&fixture, &tree, "一");
    fs::write(tree.join("file"), "1\n2\nthere\n").unwrap();
    fs::write(tree.join("new"), "there\n").unwrap();
    fixture.write("file", "1\nhere\n");
    fixture.write("new", "here\n");
    let repository = fixture.open();
    let detail = worktree_detail(&repository, &tree);
    let since_base = detail.lineage.since_base.unwrap();
    let patch = |file, range| written(&diff(&repository, file, range));

    let work_tree = tree.clone();
    assert_eq!(
        patch(&detail.changes[0], DiffRange::Uncommitted { work_tree }),
        [" 1", " 2", "+there"]
    );
    let work_tree = tree;
    assert_eq!(
        patch(&detail.changes[1], DiffRange::Untracked { work_tree }),
        ["+there"]
    );
    let committed = DiffRange::Between {
        old: since_base.merge_base,
        new: since_base.tip,
    };
    assert_eq!(patch(&since_base.files[0], committed), [" 1", "+2"]);
    assert_eq!(
        patch(&detail.changes[0], uncommitted(&repository)),
        [" 1", "+here"]
    );
}

#[test]
fn shows_the_patch_of_every_changed_file() {
    let fixture = Fixture::new();
    fixture.write("*", "1\n2\n3\n4\n5\n6\n");
    fixture.write("a", "a\n");
    fixture.write("deleted", "gone\n");
    fixture.write("old name", "1\n2\n3\n4\n5\n6\n7\n");
    fixture.commit("始まり");
    fixture.write("*", "1\n2\n3\n4\nfive\n6\n");
    fixture.git(&["add", "*"]);
    fixture.write("a", "not a star\n");
    fs::remove_file(fixture.root().join("deleted")).unwrap();
    fixture.git(&["mv", "old name", "新しい\n名前"]);
    fixture.write("新しい\n名前", "1\n2\n3\n4\n5\n6\nseven\n");
    let repository = fixture.open();

    let patches: Vec<_> = overview(&repository)
        .changes
        .iter()
        .map(|file| diff(&repository, file, uncommitted(&repository)))
        .collect();

    assert_eq!(
        patches.iter().map(written).collect::<Vec<_>>(),
        [
            vec![" 2", " 3", " 4", "-5", "+five", " 6"],
            vec!["-a", "+not a star"],
            vec!["-gone"],
            vec![" 4", " 5", " 6", "-7", "+seven"],
        ]
    );
    assert_eq!(
        patches[3].notes[1..],
        ["rename from old name", "rename to \"新しい\\n名前\""]
    );
}

#[test]
fn shows_the_patch_of_a_staged_file_before_the_first_commit() {
    let fixture = Fixture::new();
    fixture.write("f", "1\n");
    fixture.git(&["add", "f"]);
    fixture.write("f", "1\n2\n");
    let repository = fixture.open();

    let patch = diff(
        &repository,
        &overview(&repository).changes[0],
        uncommitted(&repository),
    );

    assert_eq!(written(&patch), ["+1", "+2"]);
}

#[test]
fn shows_an_untracked_file_as_git_does_once_it_is_added() {
    let fixture = Fixture::new();
    fixture.commit("始まり");
    fixture.write("binary", "\0");
    fixture.write("empty", "");
    fixture.write("text", "一\r\n\n\tthree");
    write_script(&fixture.root().join("script"), "exit");
    symlink("/dev/zero", fixture.root().join("symlink")).unwrap();
    let repository = fixture.open();
    let files = overview(&repository).changes;
    let patches = |range: DiffRange| -> Vec<Patch> {
        files
            .iter()
            .map(|file| diff(&repository, file, range.clone()))
            .collect()
    };

    let untracked = patches(untracked(&repository));
    fixture.git(&["add", "--intent-to-add", "."]);
    let added = patches(uncommitted(&repository));

    assert_eq!(files.len(), 5);
    assert_eq!(untracked, added);
}

#[test]
fn says_that_an_untracked_file_is_gone_or_is_a_repository() {
    let fixture = Fixture::new();
    fixture.git(&["init", "--quiet", "nested"]);
    let repository = fixture.open();
    let nested = &overview(&repository).changes[0];

    let patch = diff(&repository, nested, untracked(&repository));
    assert_eq!(patch.notes, ["Nested repository"]);
    assert_eq!(patch.hunks, []);

    let gone = repository.answer(&Query::Diff(DiffTarget {
        path: RepoPath::new("gone"),
        old_path: None,
        range: untracked(&repository),
    }));
    assert_eq!(
        gone,
        Err(GitError::Unreadable {
            path: RepoPath::new("gone"),
            reason: "No such file or directory (os error 2)".to_owned()
        })
    );
}

#[test]
fn reads_only_the_beginning_of_an_enormous_patch() {
    const LINE: &str = "0123456789abcde";
    const LIMIT: usize = 8 << 20;
    let fixture = Fixture::new();
    let content = format!("{LINE}\n").repeat(LIMIT / 16 + 1000);
    fixture.write("untracked", &content);
    let repository = fixture.open();
    let file = change(ChangeKind::Untracked, "untracked", lines(0, 0));
    let assert_cut = |patch: Patch| {
        assert!(patch.truncated);
        let shown = &patch.hunks[0].lines;
        assert!(shown.len() > LIMIT / 17 - 100 && shown.len() <= LIMIT / 16);
        assert!(shown.iter().all(|line| line.text == LINE));
    };

    assert_cut(diff(&repository, &file, untracked(&repository)));

    let commit = fixture.commit("始まり");
    assert_cut(diff(&repository, &file, DiffRange::Commit(commit)));
}

#[test]
fn passes_a_path_that_is_not_utf8_to_git_unchanged() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    // macOS refuses such a name on disk, so it exists only in the commit.
    let name = OsString::from_vec(b"caf\xe9".to_vec());
    let fixture = Fixture::new();
    fixture.write("content", "1\n");
    let blob = fixture.git(&["hash-object", "-w", "content"]);
    let mut entry = OsString::from(format!("100644,{},", blob.trim_end()));
    entry.push(&name);
    fixture.git(&[
        "update-index".as_ref(),
        "--add".as_ref(),
        "--cacheinfo".as_ref(),
        entry.as_os_str(),
    ]);
    fixture.git(&["commit", "--quiet", "--message", "始まり"]);
    let commit = fixture.sha("HEAD");
    let repository = fixture.open();

    let files = commit_detail(&repository, &commit).files;

    assert_eq!(files[0].path, RepoPath::new(name));
    assert_eq!(files[0].path.display(), "caf\u{fffd}");
    assert_eq!(
        written(&diff(&repository, &files[0], DiffRange::Commit(commit))),
        ["+1"]
    );
}

#[test]
fn changes_nothing_starts_nothing_and_connects_to_nobody() {
    let hostile = Hostile::new();
    let expected = ask_everything(&hostile.fixture.open());
    hostile.configure();
    hostile.make_the_index_stale();
    let outside = hostile.fixture.outside();
    let before = snapshot(&outside);

    let answers = ask_everything(&hostile.fixture.open());

    let after = snapshot(&outside);
    let changed: Vec<_> = before
        .iter()
        .filter(|(path, entry)| after.get(*path) != Some(entry))
        .map(|(path, _)| path)
        .chain(after.keys().filter(|path| !before.contains_key(*path)))
        .collect();
    assert_eq!(changed, Vec::<&PathBuf>::new());
    assert_eq!(hostile.started(), [""; 0]);
    assert!(!hostile.was_contacted());

    // The settings do not change an answer either. The only failures are those that would take a
    // connection to avoid.
    for (answer, expected) in answers.iter().zip(&expected) {
        assert_eq!(answer, expected);
    }
    assert_eq!(answers.len(), expected.len());
    // Without a rename and a merge in the history of a function, less would be asked.
    let histories = answers.iter().filter_map(|(_, answer)| match answer {
        Ok(Answer::Function(detail)) => Some((
            detail.function.name.as_str(),
            detail.function.lines.clone(),
            function_subjects(detail),
        )),
        _ => None,
    });
    let changed = vec!["submodule", "merge", "signed", "side", "two"];
    let of_one_file = [("sweep", 5..=13, changed), ("rake", 1..=3, vec!["two"])];
    assert_eq!(
        histories.collect::<Vec<_>>(),
        [of_one_file.clone(), of_one_file].concat()
    );
    let patches = answers.iter().filter_map(|(query, answer)| match query {
        Query::Diff(DiffTarget {
            range: DiffRange::Function { .. },
            ..
        }) => Some(answer.as_ref().unwrap()),
        _ => None,
    });
    let patches = patches.collect::<Vec<_>>();
    assert_eq!(patches.len(), 12);
    let is_shown =
        |answer: &&Answer| matches!(answer, Answer::Diff(patch) if patch.hunks.len() == 1);
    assert!(patches.iter().all(is_shown), "{patches:#?}");
    // The sources had another name before, so a line of an older commit asks where they went.
    for name in ["textconv", "driver"] {
        let leads_on = |(query, answer): &(Query, Result<Answer, GitError>)| {
            let (Query::HistoryOf(origin), Ok(Answer::HistoryOf(page))) = (query, answer) else {
                return false;
            };
            let Destination::Function { file, .. } = page else {
                return false;
            };
            origin.target.path == RepoPath::new(format!("{name}.rs"))
                && file.path == RepoPath::new(format!("{name}-renamed.rs"))
        };
        assert!(answers.iter().any(leads_on), "{name}");
    }
    let failures: Vec<_> = answers
        .iter()
        .filter_map(|(query, answer)| Some((query, answer.as_ref().err()?.to_string())))
        .collect();
    let incomplete = [hostile.fixture.sha("main~5"), hostile.incomplete.clone()];
    let commits = incomplete.clone().map(Query::Commit);
    // The same two commits, opened from the history of the file.
    let diffs = incomplete.map(|commit| {
        Query::Diff(DiffTarget {
            path: RepoPath::new("missing"),
            old_path: None,
            range: DiffRange::Commit(commit),
        })
    });
    let failed: Vec<_> = failures.iter().map(|(query, _)| *query).collect();
    assert_eq!(failed, commits.iter().chain(&diffs).collect::<Vec<_>>());
    for (_, reason) in &failures {
        assert!(reason.contains("lazy fetching disabled"), "{reason}");
    }
}

/// The first two numbers.
fn version_of_git(fixture: &Fixture) -> (u32, u32) {
    let version = fixture.git(&["version"]);
    let number = version.strip_prefix("git version ").unwrap();
    let mut parts = number.split('.').map(|part| part.parse().unwrap());
    (parts.next().unwrap(), parts.next().unwrap())
}

/// Without this, the test above could pass because nothing in the repository is a danger.
#[test]
fn plain_git_falls_for_every_trap_in_the_hostile_repository() {
    let hostile = Hostile::new();
    let fixture = &hostile.fixture;
    hostile.configure();
    let index = || fs::read(fixture.root().join(".git/index")).unwrap();
    let writes_the_index = |arguments: &[&str]| {
        hostile.make_the_index_stale();
        let before = index();
        fixture.git(arguments);
        index() != before
    };
    let starts = |arguments: &[&str]| {
        hostile.started();
        fixture.git(arguments);
        hostile.started()
    };

    const NO_MONITOR: [&str; 2] = ["-c", "core.fsmonitor=false"];
    const KEEP_CACHE: [&str; 2] = ["-c", "core.untrackedCache=keep"];
    let quiet = [NO_MONITOR, KEEP_CACHE].concat();
    assert!(writes_the_index(&[&quiet[..], &["status"]].concat()));
    assert!(writes_the_index(
        &[&quiet[..], &["diff", "HEAD", "--raw"]].concat()
    ));

    let has_untracked_cache = || index().windows(4).any(|name| name == b"UNTR");
    assert!(!has_untracked_cache());
    fixture.git(&[&NO_MONITOR[..], &["status"]].concat());
    assert!(has_untracked_cache());

    hostile.make_the_index_stale();
    assert_eq!(
        starts(&["status"]),
        ["fsmonitor", "fsmonitor-of-submodule", "hook"]
    );
    assert_eq!(
        starts(&["diff", "main~2", "main~1"]),
        ["driver", "external"]
    );
    assert_eq!(
        starts(&["diff", "--no-ext-diff", "main~2", "main~1"]),
        ["textconv"]
    );
    assert_eq!(starts(&["log"]), ["gpg"]);
    let log_of_lines = [
        "-c",
        "log.showSignature=false",
        "log",
        "-L5,13:textconv-renamed.rs",
    ];
    // Older versions show the lines as they are.
    let expected: &[&str] = if version_of_git(fixture) >= (2, 54) {
        &["textconv"]
    } else {
        &[]
    };
    assert_eq!(starts(&log_of_lines), expected);

    assert!(!hostile.was_contacted());
    let commit = hostile.incomplete.as_str();
    fixture.git_in(&fixture.root(), &["show", commit]);
    assert!(hostile.was_contacted());
}

#[test]
fn is_not_led_astray_by_the_environment_or_the_configuration_of_the_user() {
    let directory = tempfile::tempdir().unwrap();
    let at = |name: &str| directory.path().join(name);
    let mark = |name: &str| at(name).into_os_string();
    let external = at("external.sh");
    write_script(&external, &format!(": > '{}'", at("external").display()));
    // Only the configuration of the user or the system can ask for such a trace.
    let configuration = at("configuration");
    let trace = |kind: &str| format!("\t{kind}Target = {}\n", at(kind).display());
    let targets: String = ["normal", "perf", "event"].map(trace).concat();
    fs::write(&configuration, format!("[trace2]\n{targets}")).unwrap();
    let variables = [
        ("GIT_CONFIG_GLOBAL", configuration.into_os_string()),
        ("GIT_TRACE", mark("trace")),
        ("GIT_EXTERNAL_DIFF", external.into_os_string()),
        ("GIT_DIFF_OPTS", "-u0".into()),
        ("GIT_OPTIONAL_LOCKS", "1".into()),
    ];
    let elsewhere = [
        ("GIT_DIR", mark("nowhere")),
        ("GIT_WORK_TREE", mark("nowhere")),
        ("GIT_INDEX_FILE", mark("nowhere")),
        ("GIT_GLOB_PATHSPECS", "1".into()),
    ];
    let all: Vec<_> = variables
        .iter()
        .chain(&elsewhere)
        .map(|(name, value)| (*name, value.as_os_str()))
        .collect();

    if in_environment(
        "is_not_led_astray_by_the_environment_or_the_configuration_of_the_user",
        &all,
    ) {
        let fixture = Fixture::new();
        fixture.write("f", "1\n2\n3\n");
        fixture.commit("始まり");
        fixture.write("f", "1\nzwei\n3\n");
        let repository = fixture.open();
        let changes = overview(&repository).changes;
        assert_eq!(changes, [change(ChangeKind::Modified, "f", lines(1, 1))]);
        let patch = diff(&repository, &changes[0], uncommitted(&repository));
        assert_eq!(written(&patch), [" 1", "-2", "+zwei", " 3"]);
        return;
    }

    let marks = ["trace", "normal", "perf", "event", "external"].map(at);
    assert_eq!(marks.each_ref().map(|mark| mark.exists()), [false; 5]);
    let fixture = Fixture::new();
    fixture.write("f", "1\n");
    fixture.commit("始まり");
    fixture.write("f", "2\n");
    let plain = std::process::Command::new("git")
        .args(["diff"])
        .current_dir(fixture.root())
        .envs(variables)
        .output()
        .unwrap();
    assert!(plain.status.success());
    assert_eq!(marks.map(|mark| mark.exists()), [true; 5]);
}
