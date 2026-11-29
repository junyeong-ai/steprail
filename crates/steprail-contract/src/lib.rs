//! The formats Steprail versions because something built apart from it reads or writes them: the
//! repository contract, `steprail.toml` at a repository's root, which Steprail reads at the base
//! commit; the trailers the step tools add to the commits they make; and the picture manifest a
//! repository's pictures command writes.

mod pictures;
mod repo_contract;
mod trailers;
mod values;

pub use pictures::{ManifestError, Picture, PictureManifest};
pub use repo_contract::{
    Approval, Approver, Check, ContractError, Evidence, PicturesCommand, RepoContract,
    SetupCommand, Writable,
};
pub use trailers::StepTrailers;
pub use values::{Name, Run, Timeout, WritablePath};
