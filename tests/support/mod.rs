//! Repositories made with the real git, for tests to look at.

pub mod hostile;

use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicI64, Ordering},
};

use hiroen::{git::Repository, model::Sha};
use tempfile::TempDir;

/// The time of the first commit. Every further commit is one hour later.
pub const FIRST_COMMIT: i64 = 1_700_000_000;
pub const HOUR: i64 = 3600;

/// A work tree in a temporary directory of its own, so that worktrees and remotes can lie
/// beside it.
pub struct Fixture {
    directory: TempDir,
    commits: AtomicI64,
}

impl Fixture {
    /// An empty repository on the branch `main`.
    pub fn new() -> Self {
        Self::with_object_format("sha1")
    }

    pub fn with_object_format(format: &str) -> Self {
        let fixture = Self {
            directory: TempDir::new().unwrap(),
            commits: AtomicI64::new(0),
        };
        fs::create_dir(fixture.root()).unwrap();
        let format = format!("--object-format={format}");
        fixture.git(&["init", "--quiet", "--initial-branch=main", &format]);
        // The repository under test is read with the configuration of whoever runs the tests.
        // These are the settings of a user that would change an answer.
        for (key, value) in [
            ("core.excludesFile", "/dev/null"),
            ("core.attributesFile", "/dev/null"),
            ("core.autocrlf", "false"),
            ("core.abbrev", "auto"),
            ("diff.algorithm", "default"),
        ] {
            fixture.git(&["config", key, value]);
        }
        fixture
    }

    /// The directory that holds the repository and whatever lies beside it.
    pub fn outside(&self) -> PathBuf {
        self.directory.path().canonicalize().unwrap()
    }

    pub fn root(&self) -> PathBuf {
        self.outside().join("repo")
    }

    pub fn open(&self) -> Repository {
        Repository::discover(&self.root()).unwrap()
    }

    pub fn write(&self, path: impl AsRef<Path>, content: impl AsRef<[u8]>) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// Commits everything in the work tree.
    pub fn commit(&self, message: &str) -> Sha {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "--message", message]);
        self.sha("HEAD")
    }

    pub fn sha(&self, revision: &str) -> Sha {
        Sha::new(self.git(&["rev-parse", "--verify", revision]).trim_end())
    }

    /// Runs git in the repository and returns what it printed. Panics when git fails.
    pub fn git<S: AsRef<OsStr>>(&self, arguments: &[S]) -> String {
        let output = self.git_in(&self.root(), arguments);
        assert!(
            output.status.success(),
            "git {:?}: {}",
            arguments.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Runs git with nothing of the user's: no configuration, a fixed author, fixed dates.
    pub fn git_in<S: AsRef<OsStr>>(&self, directory: &Path, arguments: &[S]) -> Output {
        if arguments.first().is_some_and(|name| {
            ["commit", "merge", "commit-tree"].contains(&name.as_ref().to_str().unwrap())
        }) {
            self.commits.fetch_add(1, Ordering::Relaxed);
        }
        let date = format!(
            "{} +0900",
            FIRST_COMMIT + HOUR * (self.commits.load(Ordering::Relaxed) - 1)
        );
        Command::new("git")
            .args(arguments)
            .current_dir(directory)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.directory.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "庭師")
            .env("GIT_AUTHOR_EMAIL", "niwashi@example.com")
            .env("GIT_COMMITTER_NAME", "庭師")
            .env("GIT_COMMITTER_EMAIL", "niwashi@example.com")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .unwrap()
    }
}

/// Runs the test called `name` in a process of its own with `variables` in its environment.
/// Returns true in that process, where the test then goes on, and false in the first one.
pub fn in_environment(name: &str, variables: &[(&str, &OsStr)]) -> bool {
    const MARK: &str = "HIROEN_TEST_ENVIRONMENT";
    if std::env::var_os(MARK).is_some() {
        return true;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact"])
        .envs(variables.iter().copied())
        .env(MARK, "")
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && report.contains("1 passed"),
        "{report}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

/// Writes a program that `sh` runs.
pub fn write_script(path: &Path, content: &str) {
    fs::write(path, format!("#!/bin/sh\n{content}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
