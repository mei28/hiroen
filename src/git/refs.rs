//! Branches, tags and HEAD.

use std::collections::HashMap;

use crate::model::{Commit, RefLabel, Sha, Timestamp};

const LOCAL: &str = "refs/heads/";
const REMOTE: &str = "refs/remotes/";
const TAG: &str = "refs/tags/";

/// HEAD, when it has a commit, and every branch and tag, by name.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refs(pub(super) Vec<Ref>);

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Ref {
    /// The full name, such as `refs/heads/main`.
    pub(super) name: String,
    /// The commit, also for an annotated tag.
    pub(super) target: Sha,
    /// The full name of the ref this one stands for.
    pub(super) symbolic: Option<String>,
    /// Of the commit. None for an annotated tag.
    pub(super) time: Option<Timestamp>,
    pub(super) subject: String,
}

impl Ref {
    /// The name of a local branch.
    pub(super) fn branch_name(&self) -> Option<&str> {
        self.name.strip_prefix(LOCAL)
    }

    /// The name a person uses for a local or a remote branch.
    pub(super) fn short_name(&self) -> &str {
        self.branch_name()
            .or_else(|| self.name.strip_prefix(REMOTE))
            .unwrap_or(&self.name)
    }

    /// `origin/HEAD` has none: it only repeats another branch.
    fn label(&self) -> Option<RefLabel> {
        if self.symbolic.is_some() {
            return None;
        }
        let name = |prefix| self.name.strip_prefix(prefix).map(str::to_owned);
        name(LOCAL)
            .map(RefLabel::Local)
            .or_else(|| name(REMOTE).map(RefLabel::Remote))
            .or_else(|| name(TAG).map(RefLabel::Tag))
    }
}

impl Refs {
    fn find(&self, name: &str) -> Option<&Ref> {
        self.0.iter().find(|found| found.name == name)
    }

    /// None before the first commit.
    pub(super) fn head(&self) -> Option<&Ref> {
        self.find("HEAD")
    }

    pub(super) fn branch(&self, name: &str) -> Option<&Ref> {
        self.find(&format!("{LOCAL}{name}"))
    }

    pub(super) fn branches(&self) -> impl Iterator<Item = &Ref> {
        self.0.iter().filter(|found| found.branch_name().is_some())
    }

    pub(super) fn is_checked_out(&self, branch: &Ref) -> bool {
        self.head()
            .is_some_and(|head| head.symbolic.as_ref() == Some(&branch.name))
    }

    /// The branch every other one is compared with: the default branch of origin, or else
    /// `main` or `master`. A local branch comes before the remote one of the same name.
    pub(super) fn base(&self) -> Option<&Ref> {
        const ORIGIN: &str = "refs/remotes/origin/";
        let default = self
            .find("refs/remotes/origin/HEAD")
            .and_then(|head| head.symbolic.as_deref()?.strip_prefix(ORIGIN));
        default
            .into_iter()
            .chain(["main", "master"])
            .find_map(|name| {
                self.branch(name)
                    .or_else(|| self.find(&format!("{ORIGIN}{name}")))
            })
    }

    pub(super) fn label<'a>(&self, commits: impl IntoIterator<Item = &'a mut Commit>) {
        let mut labels: HashMap<&Sha, Vec<RefLabel>> = HashMap::new();
        for found in &self.0 {
            labels
                .entry(&found.target)
                .or_default()
                .extend(found.label());
        }
        for commit in commits {
            commit.refs = labels.remove(&commit.sha).unwrap_or_default();
        }
    }
}
