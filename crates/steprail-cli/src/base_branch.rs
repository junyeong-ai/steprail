//! The base branch: the branch an issue branch starts on, its base commit is on and its pull
//! request goes into. It is the branch the issue's project pins its repository to, when that is a
//! branch of the remote, and else the remote's default branch. The wrapper and the step tools read
//! it the same way, so a run and a local session continue one issue branch on one base.

use steprail_multica::{
    Issue, Multica, MulticaError, Project, ProjectId, ProjectResource, Repository,
    RepositoryIdentity,
};

use crate::git::{CommitSha, Git, GitError};

/// Which branch is the base branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BaseBranch {
    /// The branch the issue's project pins its repository to.
    Pinned(String),
    /// The remote's default branch, with the pin it does not follow, if the project has one.
    Default {
        name: String,
        unfollowed: Option<Unfollowed>,
    },
}

/// A pin of the issue's project that the base branch does not follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unfollowed {
    /// A ref that is not a branch of the remote, such as a tag or a commit, where a run only
    /// starts.
    NotABranch(String),
    /// Refs pinned among several repositories, none or more than one of which is the checkout's.
    SeveralRepositories,
}

/// Why the base branch could not be told.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BaseBranchError {
    #[error("the remote `origin` names no default branch, so the base branch is unknown")]
    NoDefaultBranch,
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Multica(#[from] MulticaError),
}

/// Why no one project is the project that lists a repository.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProjectError {
    #[error("no project lists this repository: pass --project <id>")]
    None,
    #[error("several projects list this repository ({0}): pass --project <id>")]
    Several(String),
    #[error(transparent)]
    Multica(#[from] MulticaError),
}

/// The one project that lists `repository`, where an issue of its work goes when none is named.
pub(crate) fn sole_project(
    multica: &Multica,
    repository: &RepositoryIdentity,
) -> Result<Project, ProjectError> {
    let mut listing = Vec::new();
    for project in multica.projects()? {
        if repositories_of(multica, &project.id)?
            .iter()
            .any(|listed| listed.identity() == *repository)
        {
            listing.push(project);
        }
    }
    match listing.len() {
        0 => Err(ProjectError::None),
        1 => Ok(listing.remove(0)),
        _ => Err(ProjectError::Several(
            listing
                .iter()
                .map(|project| format!("{} `{}`", project.title, project.id))
                .collect::<Vec<_>>()
                .join(", "),
        )),
    }
}

/// The repositories `project` lists, which its issues' base branch is read from.
pub(crate) fn repositories_of(
    multica: &Multica,
    project: &ProjectId,
) -> Result<Vec<Repository>, MulticaError> {
    Ok(multica
        .project_resources(project)?
        .into_iter()
        .filter_map(|resource| match resource {
            ProjectResource::Repository(repository) => Some(repository),
            ProjectResource::LocalDirectory | ProjectResource::Other(_) => None,
        })
        .collect())
}

impl BaseBranch {
    /// The base branch of `issue`'s work in the checkout `git`.
    pub(crate) fn of_issue(
        multica: &Multica,
        git: &Git,
        issue: &Issue,
    ) -> Result<Self, BaseBranchError> {
        Self::of_project(multica, git, issue.project.as_ref())
    }

    /// The base branch in the checkout `git` of the work of an issue in `project`, or in none.
    pub(crate) fn of_project(
        multica: &Multica,
        git: &Git,
        project: Option<&ProjectId>,
    ) -> Result<Self, BaseBranchError> {
        let repositories = match project {
            None => Vec::new(),
            Some(project) => repositories_of(multica, project)?,
        };
        Self::of(git, &repositories)
    }

    /// The base branch in the checkout `git` of a project that lists `repositories`. Of several, the
    /// one that is the checkout's repository is followed, as Multica tells repositories apart. A
    /// pinned ref is read as the daemon reads it: `HEAD` names the default branch, and a branch of the
    /// remote comes before a tag or a commit. A ref the checkout knows as neither a fetched branch,
    /// a tag nor a full commit hash is asked of the remote, and fetched when it is a branch there,
    /// since it may be newer than the clone. So a tag the checkout has is read as a tag even when
    /// the remote has an unfetched branch of the same name, a name git warns of as ambiguous.
    pub(crate) fn of(git: &Git, repositories: &[Repository]) -> Result<Self, BaseBranchError> {
        let mut repositories: Vec<&Repository> = repositories.iter().collect();
        if repositories.len() > 1 {
            let here = git.repository()?;
            let own: Vec<&Repository> = repositories
                .iter()
                .copied()
                .filter(|repository| repository.identity() == here)
                .collect();
            if !own.is_empty() {
                repositories = own;
            }
        }
        let pins: Vec<&str> = repositories
            .iter()
            .filter_map(|repository| repository.pinned_ref.as_deref())
            .map(str::trim)
            .filter(|pinned| !pinned.is_empty())
            .collect();
        let pinned = match (repositories.len(), pins.as_slice()) {
            (_, []) | (1, ["HEAD"]) => return Self::default(git, None),
            (1, [pinned]) => *pinned,
            _ => return Self::default(git, Some(Unfollowed::SeveralRepositories)),
        };
        if git.has_fetched_branch(pinned)? {
            return Ok(Self::Pinned(pinned.to_owned()));
        }
        let not_a_branch = || Some(Unfollowed::NotABranch(pinned.to_owned()));
        if git.has_tag(pinned)? || CommitSha::parse(pinned).is_some() {
            return Self::default(git, not_a_branch());
        }
        if git.has_remote_branch(pinned)? {
            git.fetch_branch(pinned)?;
            return Ok(Self::Pinned(pinned.to_owned()));
        }
        Self::default(git, not_a_branch())
    }

    /// The remote's default branch: as `origin/HEAD` records it, or else as the remote names it,
    /// fetched when the checkout lacks it.
    fn default(git: &Git, unfollowed: Option<Unfollowed>) -> Result<Self, BaseBranchError> {
        if let Some(name) = git.fetched_default_branch()? {
            return Ok(Self::Default { name, unfollowed });
        }
        let name = git
            .remote_default_branch()?
            .ok_or(BaseBranchError::NoDefaultBranch)?;
        if !git.has_fetched_branch(&name)? {
            git.fetch_branch(&name)?;
        }
        Ok(Self::Default { name, unfollowed })
    }

    /// The branch's name on the remote, such as `main`.
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Pinned(name) | Self::Default { name, .. } => name,
        }
    }

    /// Which branch it is, and the pin it does not follow, as the agent reads it.
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Pinned(name) => format!(
                "The base branch is `{name}`, the branch the issue's project pins its repository to."
            ),
            Self::Default {
                name,
                unfollowed: None,
            } => format!("The base branch is `{name}`, the remote's default branch."),
            Self::Default {
                name,
                unfollowed: Some(Unfollowed::NotABranch(pinned)),
            } => format!(
                "The base branch is `{name}`, the remote's default branch: the issue's project pins `{pinned}`, which is not a branch of the remote."
            ),
            Self::Default {
                name,
                unfollowed: Some(Unfollowed::SeveralRepositories),
            } => format!(
                "The base branch is `{name}`, the remote's default branch: the issue's project pins refs among several repositories, and lists this checkout's repository not once but none or several times."
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    fn pinning(pinned: Option<&str>) -> Repository {
        Repository {
            url: "https://example.com/app.git".to_owned(),
            pinned_ref: pinned.map(str::to_owned),
        }
    }

    fn default(unfollowed: Option<Unfollowed>) -> BaseBranch {
        BaseBranch::Default {
            name: "main".to_owned(),
            unfollowed,
        }
    }

    /// A clone `work` of a remote whose `main` has the tag `v1`, and which gained `develop` after
    /// the clone.
    fn clone_under(root: &Path) -> (PathBuf, Git) {
        git(
            root,
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=main",
                "remote.git",
            ],
        );
        git(root, &["clone", "--quiet", "remote.git", "upstream"]);
        let upstream = root.join("upstream");
        git(
            &upstream,
            &[
                "-c",
                "user.name=Someone",
                "-c",
                "user.email=someone@example.com",
                "commit",
                "--quiet",
                "--allow-empty",
                "--message",
                "start",
            ],
        );
        git(&upstream, &["tag", "v1"]);
        git(&upstream, &["push", "--quiet", "origin", "main", "v1"]);
        git(root, &["clone", "--quiet", "remote.git", "work"]);
        git(&upstream, &["push", "--quiet", "origin", "main:develop"]);
        let work = root.join("work");
        let checkout = Git::discover(&work).unwrap();
        (work, checkout)
    }

    fn set_origin(work: &Path, remote: &Path) {
        git(
            work,
            &["remote", "set-url", "origin", remote.to_str().unwrap()],
        );
    }

    #[test]
    fn a_pinned_branch_is_followed_even_when_newer_than_the_clone_and_any_other_pin_is_not() {
        let root = tempfile::tempdir().unwrap();
        let (work, checkout) = clone_under(root.path());
        let of = |repositories: &[Repository]| BaseBranch::of(&checkout, repositories);

        assert_eq!(
            of(&[pinning(Some(" develop "))]).unwrap(),
            BaseBranch::Pinned("develop".to_owned())
        );
        assert!(checkout.has_fetched_branch("develop").unwrap());
        assert_eq!(
            of(&[pinning(Some("develop")), pinning(None)]).unwrap(),
            default(Some(Unfollowed::SeveralRepositories))
        );
        let origin = String::from_utf8(
            Command::new("git")
                .args(["remote", "get-url", "origin"])
                .current_dir(&work)
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap();
        let this = Repository {
            url: origin.trim().to_owned(),
            pinned_ref: Some("develop".to_owned()),
        };
        for listed in [
            [this.clone(), pinning(Some("v1"))],
            [pinning(Some("v1")), this.clone()],
        ] {
            assert_eq!(
                of(&listed).unwrap(),
                BaseBranch::Pinned("develop".to_owned())
            );
        }
        for unpinned in [
            &[][..],
            &[pinning(None)],
            &[pinning(Some(" ")), pinning(None)],
            &[pinning(Some("HEAD"))],
        ] {
            assert_eq!(of(unpinned).unwrap(), default(None));
        }

        set_origin(&work, &root.path().join("gone.git"));
        let commit = checkout.head().unwrap().to_string();
        for known_offline in ["v1", commit.as_str()] {
            assert_eq!(
                of(&[pinning(Some(known_offline))]).unwrap(),
                default(Some(Unfollowed::NotABranch(known_offline.to_owned())))
            );
        }
        assert!(matches!(
            of(&[pinning(Some("release"))]),
            Err(BaseBranchError::Git(_))
        ));
    }

    #[test]
    fn the_default_branch_is_asked_of_the_remote_when_origin_head_cannot_tell_it() {
        let root = tempfile::tempdir().unwrap();
        let (work, checkout) = clone_under(root.path());
        let origin_head = "refs/remotes/origin/HEAD";
        for unusable in [
            &[
                "update-ref",
                "--no-deref",
                origin_head,
                "refs/remotes/origin/main",
            ][..],
            &["symbolic-ref", origin_head, "refs/remotes/origin/renamed"],
            &["remote", "set-head", "origin", "--delete"],
        ] {
            git(&work, unusable);
            assert_eq!(BaseBranch::of(&checkout, &[]).unwrap(), default(None));
        }

        git(
            root.path(),
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=unborn",
                "empty.git",
            ],
        );
        set_origin(&work, &root.path().join("empty.git"));
        assert!(matches!(
            BaseBranch::of(&checkout, &[]),
            Err(BaseBranchError::NoDefaultBranch)
        ));
    }
}
