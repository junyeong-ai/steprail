//! The formats Steprail versions because something built apart from it reads or writes them: the
//! repository contract, `steprail.toml` at a repository's root, which Steprail reads at the base
//! commit; the trailers the step tools add to the commits they make; the picture manifest a
//! repository's pictures command writes; the items a repository's roadmap command prints; where the
//! work on each branch stands, as a repository's branches command prints it; and the reports
//! `steprail publish --format json` and `steprail work --format json` print for the repository's
//! tooling. Each has a JSON Schema (`schemas`).

mod branches;
mod pictures;
mod publish_report;
mod repo_contract;
mod roadmap;
mod schemas;
mod trailers;
mod values;
mod work_report;

pub use branches::{BranchFact, BranchFacts, BranchFactsError};
pub use pictures::{ManifestError, Picture, PictureManifest};
pub use publish_report::{
    NoticeAct, NoticeDone, NoticeFailed, NoticeReport, PublishReport, PublishedPaths,
    PublishedScopes, ScopeKind, SharedScope, Sharing, Skip, WorktreeOutcome, WorktreeReport,
};
pub use repo_contract::{
    Approval, Approver, BranchesCommand, ChangedSources, Check, CheckWhen, ContractError, Evidence,
    HostCommand, PicturesCommand, PullRequestCommand, RepoContract, RequirementsCommand,
    RoadmapCommand, ScopesCommand, SetupCommand, SnapshotContent, SnapshotPaths, Writable,
};
pub use roadmap::{PlannedItem, RoadmapItem, RoadmapItems, RoadmapItemsError};
pub use schemas::{ContractSchema, schemas};
pub use trailers::{ApprovalTrailers, ApprovingMember, PlanRevisionTrailers, StepTrailers};
pub use values::{Name, Run, ScopePrefix, Timeout, WritablePath};
pub use work_report::{LeftReason, WorkOutcome, WorkReport, WorkSkip, WorkedIssue};
