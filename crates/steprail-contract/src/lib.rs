//! The formats Steprail versions because something built apart from it reads or writes them. Today
//! that is the repository contract: `steprail.toml` at a repository's root, which Steprail reads at a
//! run's base commit.

mod repo_contract;
mod values;

pub use repo_contract::{ContractError, RepoContract, SetupCommand, Writable};
pub use values::{Run, Timeout, WritablePath};
