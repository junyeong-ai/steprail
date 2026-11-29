//! The formats Steprail versions because something built apart from it reads or writes them: the
//! repository contract, `steprail.toml` at a repository's root, which Steprail reads at the base
//! commit; and the trailers the step tools add to the commits they make.

mod repo_contract;
mod trailers;
mod values;

pub use repo_contract::{Check, ContractError, RepoContract, SetupCommand, Writable};
pub use trailers::StepTrailers;
pub use values::{Name, Run, Timeout, WritablePath};
