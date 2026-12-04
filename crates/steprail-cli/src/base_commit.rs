use steprail_contract::{ContractError, RepoContract};

use crate::base_branch::BaseBranch;
use crate::git::{CommitSha, Git, GitError};

/// The commit HEAD's branch started from on the base branch, and the repository contract there.
/// A branch's own changes to `steprail.toml` widen nothing until they reach the base branch.
#[derive(Debug)]
pub(crate) struct Base {
    pub(crate) branch: BaseBranch,
    pub(crate) commit: CommitSha,
    /// `None` when the base commit has no `steprail.toml`.
    pub(crate) contract: Option<RepoContract>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum BaseError {
    #[error(
        "`{file}` at the base commit {commit} cannot be read: {source}\nThe step tools commit nothing on this branch until it starts from a commit of the base branch whose contract is readable: tell the person to fix the contract on the base branch with a commit made without the step tools, then to rebase or merge this branch onto that commit.",
        file = RepoContract::FILE
    )]
    Contract {
        commit: CommitSha,
        source: ContractError,
    },
    #[error(transparent)]
    Git(#[from] GitError),
}

impl Base {
    pub(crate) fn read(git: &Git, branch: BaseBranch) -> Result<Self, BaseError> {
        let commit = git.base_commit(branch.name())?;
        let contract = git
            .file_at(&commit, RepoContract::FILE)?
            .map(|text| RepoContract::parse(&text))
            .transpose()
            .map_err(|source| BaseError::Contract {
                commit: commit.clone(),
                source,
            })?;
        Ok(Self {
            branch,
            commit,
            contract,
        })
    }
}
