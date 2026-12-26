//! What [`Repository`] answers about repositories made with the real git.

mod support;

use std::{fs, os::unix::fs::symlink, path::Path};

use hiroen::{
    git::{GitError, Repository},
    model::{
        Answer, Branch, ChangeKind, ChangedFile, Churn, Commit, Divergence, Head, Overview, Query,
        RECENT_COMMITS, RefLabel, RepoPath, Sha, Standing, Worktree, WorktreeState,
    },
};
use support::{FIRST_COMMIT, Fixture, HOUR, in_environment, write_script};

fn overview(repository: &Repository) -> Overview {
    match repository.answer(&Query::Overview).unwrap() {
        Answer::Overview(overview) => overview,
        other => panic!("{other:?}"),
    }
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

#[test]
fn does_not_open_with_a_git_that_would_ignore_a_protection() {
    let directory = tempfile::tempdir().unwrap();
    write_script(&directory.path().join("git"), "echo 'git version 2.44.9'");
    if !in_environment(
        "does_not_open_with_a_git_that_would_ignore_a_protection",
        &[("PATH", directory.path().as_os_str())],
    ) {
        return;
    }

    let error = Repository::discover("/".as_ref()).err().unwrap();

    assert_eq!(error, GitError::TooOld { found: (2, 44) });
    assert_eq!(
        error.to_string(),
        "git 2.44 では動きません。2.45 以降が必要です"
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
            commit(
                &main,
                2,
                &[&first],
                &[RefLabel::Remote("origin/main".to_owned())],
                "two line subject"
            ),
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

#[test]
fn reads_the_history_again_only_after_a_ref_has_moved() {
    let fixture = Fixture::new();
    let first = fixture.commit("始まり");
    fixture.commit("two");
    fixture.commit("three");
    let repository = fixture.open();
    let before = overview(&repository);

    // Without its first commit, git cannot walk the history to the end.
    let (directory, file) = first.as_str().split_at(2);
    let object = fixture
        .root()
        .join(".git/objects")
        .join(directory)
        .join(file);
    let aside = fixture.outside().join("aside");
    fs::rename(&object, &aside).unwrap();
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

    fs::rename(&aside, &object).unwrap();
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
