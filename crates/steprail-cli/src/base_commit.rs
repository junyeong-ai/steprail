use steprail_contract::{ContractError, RepoContract};

use crate::git::{CommitSha, Git, GitError};

/// The commit HEAD's branch started from on the remote's default branch, and the repository
/// contract there. A branch's own changes to `steprail.toml` widen nothing until they reach the
/// default branch.
#[derive(Debug)]
pub(crate) struct Base {
    pub(crate) commit: CommitSha,
    /// `None` when the base commit has no `steprail.toml`.
    pub(crate) contract: Option<RepoContract>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum BaseError {
    #[error(
        "`refs/remotes/origin/HEAD` is not set, so the base commit is unknown; run `git remote set-head origin --auto`"
    )]
    NoRemoteHead,
    #[error("`{file}` at the base commit {commit} cannot be read: {source}", file = RepoContract::FILE)]
    Contract {
        commit: CommitSha,
        source: ContractError,
    },
    #[error(transparent)]
    Git(#[from] GitError),
}

impl Base {
    pub(crate) fn read(git: &Git) -> Result<Self, BaseError> {
        let commit = git.base_commit()?.ok_or(BaseError::NoRemoteHead)?;
        let contract = git
            .file_at(&commit, RepoContract::FILE)?
            .map(|text| RepoContract::parse(&text))
            .transpose()
            .map_err(|source| BaseError::Contract {
                commit: commit.clone(),
                source,
            })?;
        Ok(Self { commit, contract })
    }
}
