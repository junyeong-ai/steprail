//! `steprail roadmap`: keeps an issue on the board for each item of the repository's roadmap, as
//! the command its contract declares prints them, so that people see the work not started yet and
//! comment on it there. The roadmap stays in git. An item's issue follows its item until it records
//! a branch, as the work's own issue, and Steprail closes it only when the roadmap says the item was
//! done or dropped, or when it cannot tell and every sub-issue the work was broken into is finished.
//! An item that leaves the roadmap without being done is recorded on its issue, so that its key,
//! coming back, takes the issue up again. A run writes only what changed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::process::Command;
use std::time::Duration;

use jiff::Timestamp;
use steprail_contract::{
    ContractError, PlannedItem, PullRequestCommand, RepoContract, RequirementsCommand,
    RoadmapCommand, RoadmapItem, RoadmapItems, RoadmapItemsError, ScopesCommand,
};
use steprail_multica::{
    Issue, IssueKey, IssueUpdate, MetadataValue, Multica, MulticaError, NewIssue, Project,
    ProjectId, RepositoryIdentity, RunStart, StatusCatalog, StatusCategory, StatusKey,
};
use steprail_process::{Captured, output_within};

use crate::base_branch::{self, BaseBranch, BaseBranchError, ProjectError};
use crate::git::{CommitSha, Git, GitError};
use crate::issue_branch;
use crate::issue_status::{self, Keep, Left};
use crate::output;
use crate::planned_scopes::{self, DeclareError};
use crate::publish::{self, PublishError, Reads};
use crate::snapshot::Scope;
use crate::timeout::Failed;

/// The metadata key an item issue records its item's key under.
pub(crate) const ITEM_KEY: &str = "steprail.roadmap_item";
/// The metadata key an item issue records its item's refs under, as a JSON array.
const REFS_KEY: &str = "steprail.roadmap_refs";
/// The metadata key an item issue records under when its item left the roadmap without the roadmap
/// saying it was done: answered `dropped`, or `unknown`.
const LEFT_KEY: &str = "steprail.roadmap_left";

/// What a run is asked.
#[derive(Debug, Clone, Default)]
pub(crate) struct Asked {
    /// The project new items' issues are created in, by title or id; else the one project that
    /// lists the repository.
    pub(crate) project: Option<String>,
    /// Read the roadmap and the board, say what would be written, and write nothing.
    pub(crate) dry_run: bool,
}

/// Why a run wrote nothing.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RoadmapError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error(transparent)]
    BaseBranch(#[from] BaseBranchError),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Publish(#[from] PublishError),
    #[error(transparent)]
    Declare(#[from] DeclareError),
    #[error(
        "{issue} is the item's issue, but does not record the item yet: {cause}; the next run takes it up"
    )]
    Unrecorded {
        issue: IssueKey,
        cause: MulticaError,
    },
    #[error("the base branch `{branch}` has no `{file}` at {head}, so it declares no roadmap", file = RepoContract::FILE)]
    NoContract { branch: String, head: CommitSha },
    #[error("`{file}` on the base branch `{branch}` at {head} cannot be read: {cause}", file = RepoContract::FILE)]
    Contract {
        branch: String,
        head: CommitSha,
        cause: ContractError,
    },
    #[error(
        "`{file}` on the base branch `{branch}` at {head} declares no `[roadmap]` command",
        file = RepoContract::FILE
    )]
    NoCommand { branch: String, head: CommitSha },
    #[error("the roadmap command could not be started: {0}")]
    Spawn(io::Error),
    #[error("the roadmap command {failed}; nothing was written. Its output:\n{output}")]
    Failed { failed: Failed, output: String },
    #[error(
        "the roadmap command printed what is not `{file}`; nothing was written:\n{cause}",
        file = RoadmapItems::schema_file()
    )]
    Unreadable { cause: RoadmapItemsError },
    #[error("the roadmap command's items cannot be kept; nothing was written:\n{}", .0.join("\n"))]
    Invalid(Vec<String>),
}

/// What a run did, or would do, to each item's issue.
#[derive(Debug)]
pub(crate) enum Kept {
    /// What a dry run would write.
    Planned(Vec<(String, Step)>),
    /// What a run wrote.
    Written(Vec<(String, Did)>),
}

/// What an item's issue asks for, as read before anything is written.
#[derive(Debug)]
pub(crate) enum Step {
    /// The item has no issue: one is created.
    Create(PlannedItem),
    /// Its issue records no branch and is brought to it in `fields`, none when it matches.
    Align {
        issue: Issue,
        item: PlannedItem,
        fields: Vec<Field>,
    },
    /// It is on the roadmap again, and its issue records that it left: the record goes, the issue
    /// is reopened when `reopen`, and it is brought to the item in `fields` while it records no
    /// branch.
    Return {
        issue: Issue,
        item: PlannedItem,
        fields: Vec<Field>,
        reopen: bool,
    },
    /// Its issue moves to `to`, for `why`.
    Close {
        issue: Issue,
        to: StatusKey,
        why: Closing,
    },
    /// The roadmap cannot tell whether it was done or dropped, and its issue has not been told: a
    /// note on it asks people to close it, or says it closes once its open sub-issues finish when
    /// `sub_issues_open`, and that it is reopened if the key comes back when `reopens`. The issue
    /// records that the item left.
    Note {
        issue: Issue,
        key: String,
        reopens: bool,
        sub_issues_open: bool,
    },
    Told(Told),
    Failed(String),
}

/// Why a run closes an item's issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Closing {
    /// The roadmap says the item was done.
    Done,
    /// The roadmap says the item was dropped.
    Dropped,
    /// The roadmap cannot tell whether it was done or dropped, and every sub-issue the work was
    /// broken into is finished: done if one of them is, else dropped.
    SubIssuesFinished,
}

impl Closing {
    /// Whether the item left without the roadmap saying it was done, which its issue records so
    /// that the key coming back reopens it.
    fn records_left(self) -> bool {
        !matches!(self, Self::Done)
    }
}

/// What a run says of an item's issue and writes nothing for.
#[derive(Debug)]
pub(crate) enum Told {
    /// Its issue records a branch, so the work keeps it.
    Working(IssueKey),
    /// Its issue stays where it is though the roadmap's answer would move it to `wanted`.
    Left {
        issue: IssueKey,
        wanted: StatusKey,
        left: Left,
    },
    /// The roadmap plans it, but people ended its issue: nothing creates another.
    Ended { issue: IssueKey, status: StatusKey },
    /// The roadmap cannot tell whether it was done or dropped: its issue stays, as it was told.
    Unknown(IssueKey),
}

/// What a run did to an item's issue.
#[derive(Debug)]
pub(crate) enum Did {
    Created(IssueKey),
    /// It took up `issue`, an unfinished issue of the project with the item's title, beside which
    /// Multica creates no other, and brought it to the item in `fields`.
    Adopted {
        issue: IssueKey,
        fields: Vec<Field>,
    },
    Aligned {
        issue: IssueKey,
        fields: Vec<Field>,
    },
    Returned {
        issue: IssueKey,
        fields: Vec<Field>,
        reopened: bool,
    },
    Closed {
        issue: IssueKey,
        to: StatusKey,
        why: Closing,
    },
    Noted(IssueKey),
    Told(Told),
    Failed(String),
}

/// What of an item's issue follows the item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Title,
    Description,
    Refs,
    PlannedScopes,
}

/// Keeps the issues of the roadmap the checkout `git`'s repository declares, as `asked`, at `now`.
pub(crate) fn run(
    git: &Git,
    multica: &Multica,
    asked: &Asked,
    now: Timestamp,
) -> Result<Kept, RoadmapError> {
    let mut reads = Reads::new(multica, git)?;
    let projects = multica.projects()?;
    let project = match &asked.project {
        Some(name) => Project::named(&projects, name)?,
        None => base_branch::sole_project(multica, reads.repository())?,
    };
    let base_branch = BaseBranch::of_project(multica, git, Some(&project.id))?;
    let branch = base_branch.name();
    git.fetch_branches(&[branch])?;
    let head = git.fetched_head(branch)?;
    let contract = match git.file_at(&head, RepoContract::FILE)? {
        None => {
            return Err(RoadmapError::NoContract {
                branch: branch.to_owned(),
                head,
            });
        }
        Some(text) => RepoContract::parse(&text).map_err(|cause| RoadmapError::Contract {
            branch: branch.to_owned(),
            head: head.clone(),
            cause,
        })?,
    };
    let Some(command) = &contract.roadmap else {
        return Err(RoadmapError::NoCommand {
            branch: branch.to_owned(),
            head,
        });
    };
    let tracked = tracked(reads.recording());
    let items = listed(git, command, branch, &head, tracked.keys())?;
    let scopes = checked(&items, &tracked, contract.scopes.as_ref())?;
    let board = Board {
        multica,
        catalog: reads.catalog().clone(),
        repository: reads.repository().clone(),
        workflows: projects
            .iter()
            .filter(|listed| listed.workflow.is_some())
            .map(|listed| listed.id.clone())
            .collect(),
        project,
        now,
    };
    let mut steps = Vec::new();
    for item in items.items {
        let key = item.key().to_owned();
        let planned = board.steps(item, tracked.get(&key).map_or(&[], Vec::as_slice), &scopes);
        match planned {
            Ok(planned) => steps.extend(planned.into_iter().map(|step| (key.clone(), step))),
            Err(error) => steps.push((key, Step::Failed(error.to_string()))),
        }
    }
    if asked.dry_run {
        return Ok(Kept::Planned(steps));
    }
    Ok(Kept::Written(
        steps
            .into_iter()
            .map(|(key, step)| {
                let did = board
                    .apply(&mut reads, step, scopes.get(&key))
                    .unwrap_or_else(|error| Did::Failed(error.to_string()));
                (key, did)
            })
            .collect(),
    ))
}

/// The unfinished item issues among `recording`, by their items' keys.
fn tracked(recording: &[Issue]) -> BTreeMap<String, Vec<Issue>> {
    let mut tracked: BTreeMap<String, Vec<Issue>> = BTreeMap::new();
    for issue in recording {
        if let Some(key) = item_key(issue) {
            tracked
                .entry(key.to_owned())
                .or_default()
                .push(issue.clone());
        }
    }
    tracked
}

/// Whether `issue` records a branch, or a record that cannot be read: its work keeps it, and
/// nothing of the item is written over it.
fn records_branch(issue: &Issue) -> bool {
    !matches!(issue_branch::recorded(issue), Ok(None))
}

/// The key of the item `issue` keeps, if it is an item issue.
pub(crate) fn item_key(issue: &Issue) -> Option<&str> {
    match issue.metadata.get(ITEM_KEY) {
        Some(MetadataValue::String(key)) if !key.is_empty() => Some(key),
        _ => None,
    }
}

/// The refs of the item `issue` keeps, none when it records none or ones that cannot be read.
fn item_refs(issue: &Issue) -> Vec<String> {
    match issue.metadata.get(REFS_KEY) {
        Some(MetadataValue::String(json)) => serde_json::from_str(json).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Why no one item issue is the one a name names.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ItemError {
    #[error(
        "no unfinished issue of this repository keeps a roadmap item whose key or ref is `{0}`; `steprail roadmap` creates the issues of the roadmap's items"
    )]
    None(String),
    #[error(
        "`{name}` is the key or a ref of several roadmap items, whose issues are {}; give the key of the one you mean",
        listed_keys(.issues.iter())
    )]
    Several { name: String, issues: Vec<IssueKey> },
}

/// The one item issue among `recording`, the unfinished issues of a repository, whose item has the
/// key or a ref `name`.
pub(crate) fn item_named(recording: &[Issue], name: &str) -> Result<Issue, ItemError> {
    let mut named: Vec<&Issue> = recording
        .iter()
        .filter(|issue| {
            item_key(issue).is_some_and(|key| key == name)
                || item_refs(issue).iter().any(|reference| reference == name)
        })
        .collect();
    match named.len() {
        0 => Err(ItemError::None(name.to_owned())),
        1 => Ok(named.remove(0).clone()),
        _ => Err(ItemError::Several {
            name: name.to_owned(),
            issues: named.into_iter().map(|issue| issue.key.clone()).collect(),
        }),
    }
}

/// What `command` prints, given the `tracked` keys, for the roadmap the base branch `branch` holds
/// at `head`.
fn listed<'a>(
    git: &Git,
    command: &RoadmapCommand,
    branch: &str,
    head: &CommitSha,
    tracked: impl Iterator<Item = &'a String>,
) -> Result<RoadmapItems, RoadmapError> {
    let mut run = Command::new("sh");
    run.arg("-c")
        .arg(command.run.as_ref())
        .current_dir(git.root())
        .env(PullRequestCommand::BASE_BRANCH_VARIABLE, branch)
        .env(
            RequirementsCommand::BASE_BRANCH_HEAD_VARIABLE,
            head.to_string(),
        );
    let input = tracked.fold(String::new(), |mut input, key| {
        input.push_str(key);
        input.push('\n');
        input
    });
    let limit =
        Duration::try_from(command.timeout.duration()).expect("a timeout is a positive duration");
    match output_within(&mut run, Some(input.as_bytes()), limit).map_err(RoadmapError::Spawn)? {
        Captured::TimedOut => Err(RoadmapError::Failed {
            failed: Failed::TimedOut(command.timeout),
            output: String::new(),
        }),
        Captured::Exited(printed) if printed.status.success() => {
            RoadmapItems::parse(&String::from_utf8_lossy(&printed.stdout))
                .map_err(|cause| RoadmapError::Unreadable { cause })
        }
        Captured::Exited(printed) => {
            let mut written = printed.stdout;
            written.extend(printed.stderr);
            Err(RoadmapError::Failed {
                failed: Failed::Exited(printed.status),
                output: output::tail(&written),
            })
        }
    }
}

/// The scopes of each planned item, once every tracked key has an answer and every scope is one
/// the contract's scopes command accepts.
fn checked(
    items: &RoadmapItems,
    tracked: &BTreeMap<String, Vec<Issue>>,
    command: Option<&ScopesCommand>,
) -> Result<BTreeMap<String, BTreeSet<Scope>>, RoadmapError> {
    let answered: BTreeSet<&str> = items.items.iter().map(RoadmapItem::key).collect();
    let mut problems: Vec<String> = tracked
        .keys()
        .filter(|key| !answered.contains(key.as_str()))
        .map(|key| format!("`{key}` was given as a tracked key but is not answered"))
        .collect();
    let mut scopes = BTreeMap::new();
    for item in &items.items {
        if let RoadmapItem::Planned(item) = item {
            match planned_scopes::scopes_of(&item.scopes, command) {
                Ok(checked) => {
                    scopes.insert(item.key.clone(), checked);
                }
                Err(error) => problems.push(format!("`{}`: {error}", item.key)),
            }
        }
    }
    if problems.is_empty() {
        Ok(scopes)
    } else {
        Err(RoadmapError::Invalid(problems))
    }
}

/// What a run reads once and writes through.
struct Board<'a> {
    multica: &'a Multica,
    catalog: StatusCatalog,
    repository: RepositoryIdentity,
    /// The projects that follow a workflow of their own.
    workflows: BTreeSet<ProjectId>,
    /// Where new items' issues are created.
    project: Project,
    now: Timestamp,
}

impl Board<'_> {
    /// What `item` asks of `issues`, the unfinished issues that keep it.
    fn steps(
        &self,
        item: RoadmapItem,
        issues: &[Issue],
        scopes: &BTreeMap<String, BTreeSet<Scope>>,
    ) -> Result<Vec<Step>, MulticaError> {
        let (wanted, why) = match item {
            RoadmapItem::Planned(item) => {
                let scopes = scopes.get(&item.key);
                return Ok(vec![match issues {
                    [] => match self.ended(&item.key)? {
                        Some(ended) if self.reopens(&ended) => Step::Return {
                            fields: self.differences(&ended, &item, scopes),
                            issue: ended,
                            item,
                            reopen: true,
                        },
                        Some(ended) if has_left(&ended) && self.follows_workflow(&ended) => {
                            Step::Told(Told::Left {
                                issue: ended.key,
                                wanted: StatusKey::todo(),
                                left: Left::Workflow(ended.status),
                            })
                        }
                        Some(ended) => Step::Told(Told::Ended {
                            issue: ended.key,
                            status: ended.status,
                        }),
                        None => Step::Create(item),
                    },
                    [issue] if has_left(issue) => Step::Return {
                        fields: if records_branch(issue) {
                            Vec::new()
                        } else {
                            self.differences(issue, &item, scopes)
                        },
                        issue: issue.clone(),
                        item,
                        reopen: false,
                    },
                    [issue] if records_branch(issue) => {
                        Step::Told(Told::Working(issue.key.clone()))
                    }
                    [issue] => Step::Align {
                        fields: self.differences(issue, &item, scopes),
                        issue: issue.clone(),
                        item,
                    },
                    shared => Step::Failed(format!(
                        "several unfinished issues keep it ({}); cancel all but one",
                        listed_keys(shared.iter().map(|issue| &issue.key))
                    )),
                }]);
            }
            RoadmapItem::Unknown { key } => {
                let mut steps = Vec::new();
                for issue in issues {
                    let finished = sub_issues_finished(self.multica, &self.catalog, issue)?;
                    steps.extend(match finished {
                        SubIssues::Finished(to) => {
                            self.close(issue, &to, Closing::SubIssuesFinished)
                        }
                        _ if has_left(issue) => Some(Step::Told(Told::Unknown(issue.key.clone()))),
                        finished => Some(Step::Note {
                            issue: issue.clone(),
                            key: key.clone(),
                            reopens: !records_branch(issue) && !self.follows_workflow(issue),
                            sub_issues_open: finished == SubIssues::Open,
                        }),
                    });
                }
                return Ok(steps);
            }
            RoadmapItem::Done { .. } => (StatusKey::done(), Closing::Done),
            RoadmapItem::Dropped { .. } => (StatusKey::cancelled(), Closing::Dropped),
        };
        Ok(issues
            .iter()
            .filter_map(|issue| self.close(issue, &wanted, why))
            .collect())
    }

    /// What closing `issue` in `to` for `why` asks, where its status lets it be moved.
    fn close(&self, issue: &Issue, to: &StatusKey, why: Closing) -> Option<Step> {
        match issue_status::keep(
            &issue.status,
            to,
            &self.catalog,
            self.follows_workflow(issue),
        ) {
            Keep::Already => None,
            Keep::Move => Some(Step::Close {
                issue: issue.clone(),
                to: to.clone(),
                why,
            }),
            Keep::Left(left) => Some(Step::Told(Told::Left {
                issue: issue.key.clone(),
                wanted: to.clone(),
                left,
            })),
        }
    }

    /// Whether `issue`'s project follows a workflow of its own, whose statuses Steprail leaves to it.
    fn follows_workflow(&self, issue: &Issue) -> bool {
        issue
            .project
            .as_ref()
            .is_some_and(|project| self.workflows.contains(project))
    }

    /// Whether the ended `issue` is reopened when its item comes back to the roadmap: its item left
    /// without the roadmap saying it was done, so it was closed as dropped or by people who could not
    /// tell either, and no branch or workflow of its own keeps it.
    fn reopens(&self, issue: &Issue) -> bool {
        has_left(issue) && !records_branch(issue) && !self.follows_workflow(issue)
    }

    /// The latest finished issue of this repository that kept the item `key`, if people ended one.
    fn ended(&self, key: &str) -> Result<Option<Issue>, MulticaError> {
        let unfinished = self.catalog.unfinished();
        let finished: Vec<StatusKey> = self
            .catalog
            .all()
            .into_iter()
            .filter(|status| !unfinished.contains(status))
            .collect();
        Ok(self
            .multica
            .issues_with_metadata(ITEM_KEY, key, &finished)?
            .into_iter()
            .filter(|issue| {
                matches!(issue_branch::recorded_repository(issue), Ok(Some(recorded)) if recorded == self.repository)
            })
            .max_by_key(|issue| issue.number))
    }

    /// What of `issue` differs from `item`, whose planned scopes are `scopes`.
    fn differences(
        &self,
        issue: &Issue,
        item: &PlannedItem,
        scopes: Option<&BTreeSet<Scope>>,
    ) -> Vec<Field> {
        let refs = refs_json(item);
        let recorded_refs = match issue.metadata.get(REFS_KEY) {
            Some(MetadataValue::String(json)) => Some(json.clone()),
            _ => None,
        };
        let scopes = scopes.cloned().unwrap_or_default();
        [
            (Field::Title, issue.title != item.title),
            (Field::Description, issue.description != described(item)),
            (Field::Refs, recorded_refs != refs),
            (
                Field::PlannedScopes,
                planned_scopes::declaring(issue, scopes, self.now).changed,
            ),
        ]
        .into_iter()
        .filter_map(|(field, differs)| differs.then_some(field))
        .collect()
    }

    /// Does what `step` asks, bringing an issue to its item's planned `scopes`.
    fn apply(
        &self,
        reads: &mut Reads<'_>,
        step: Step,
        scopes: Option<&BTreeSet<Scope>>,
    ) -> Result<Did, RoadmapError> {
        match step {
            Step::Create(item) => self.created(&item, scopes),
            Step::Align {
                issue,
                item,
                fields,
            } => {
                self.align(&issue, &item, &fields, scopes)?;
                Ok(Did::Aligned {
                    issue: issue.key,
                    fields,
                })
            }
            Step::Return {
                issue,
                item,
                fields,
                reopen,
            } => {
                if reopen {
                    self.multica
                        .set_status(&issue.id, &StatusKey::todo(), RunStart::Suppressed)?;
                }
                self.multica.delete_metadata(&issue.id, LEFT_KEY)?;
                self.align(&issue, &item, &fields, scopes)?;
                Ok(Did::Returned {
                    issue: issue.key,
                    fields,
                    reopened: reopen,
                })
            }
            Step::Close { issue, to, why } => {
                if records_branch(&issue) {
                    publish::clear(reads, &issue, self.now)?;
                }
                if why.records_left() {
                    self.multica
                        .set_metadata(&issue.id, LEFT_KEY, &self.now.to_string())?;
                }
                self.multica
                    .set_status(&issue.id, &to, RunStart::Suppressed)?;
                Ok(Did::Closed {
                    issue: issue.key,
                    to,
                    why,
                })
            }
            Step::Note {
                issue,
                key,
                reopens,
                sub_issues_open,
            } => {
                self.multica.comment(
                    &issue.id,
                    None,
                    &left_note(&key, reopens, sub_issues_open),
                )?;
                self.multica
                    .set_metadata(&issue.id, LEFT_KEY, &self.now.to_string())?;
                Ok(Did::Noted(issue.key))
            }
            Step::Told(told) => Ok(Did::Told(told)),
            Step::Failed(error) => Ok(Did::Failed(error)),
        }
    }

    /// Creates the issue of `item`, or takes up the one Multica names when it refuses to create
    /// another with the item's title beside it, and records the item on it.
    fn created(
        &self,
        item: &PlannedItem,
        scopes: Option<&BTreeSet<Scope>>,
    ) -> Result<Did, RoadmapError> {
        let description = described(item);
        let created = self.multica.create_issue(&NewIssue {
            title: &item.title,
            description: &description,
            project: self.project.id.as_ref(),
            parent: None,
            assignee: None,
            status: Some(&StatusKey::todo()),
            on_pull_request_merge: None,
        });
        let (issue, adopted) = match created {
            Ok(issue) => (issue, false),
            Err(refused) => match self.adoptable(item)? {
                Some(issue) => (issue, true),
                None => return Err(refused.into()),
            },
        };
        let recorded = issue_branch::record_repository(self.multica, &issue, &self.repository)
            .and_then(|()| match item_key(&issue) {
                Some(_) => Ok(()),
                None => self.multica.set_metadata(&issue.id, ITEM_KEY, &item.key),
            });
        if let Err(cause) = recorded {
            return Err(RoadmapError::Unrecorded {
                issue: issue.key,
                cause,
            });
        }
        let fields = if records_branch(&issue) {
            Vec::new()
        } else {
            let fields = self.differences(&issue, item, scopes);
            self.align(&issue, item, &fields, scopes)?;
            fields
        };
        Ok(if adopted {
            Did::Adopted {
                issue: issue.key,
                fields,
            }
        } else {
            Did::Created(issue.key)
        })
    }

    /// The one unfinished issue of the project with `item`'s title, beside which Multica creates no
    /// other, that may be its issue: one that keeps no other item and records no other repository.
    fn adoptable(&self, item: &PlannedItem) -> Result<Option<Issue>, MulticaError> {
        let mut eligible: Vec<Issue> = self
            .multica
            .issues_titled(
                &self.project.id,
                None,
                &item.title,
                &self.catalog.unfinished(),
            )?
            .into_iter()
            .filter(|issue| {
                item_key(issue).is_none_or(|key| key == item.key)
                    && issue_branch::recorded_repository(issue).is_ok_and(|recorded| {
                        recorded.is_none_or(|recorded| recorded == self.repository)
                    })
            })
            .collect();
        Ok(match eligible.len() {
            1 => eligible.pop(),
            _ => None,
        })
    }

    /// Writes `fields` of `item` on `issue`.
    fn align(
        &self,
        issue: &Issue,
        item: &PlannedItem,
        fields: &[Field],
        scopes: Option<&BTreeSet<Scope>>,
    ) -> Result<(), RoadmapError> {
        let description = described(item);
        self.multica.update_issue(
            &issue.id,
            &IssueUpdate {
                title: fields
                    .contains(&Field::Title)
                    .then_some(item.title.as_str()),
                description: fields
                    .contains(&Field::Description)
                    .then_some(description.as_str()),
                ..IssueUpdate::default()
            },
        )?;
        if fields.contains(&Field::Refs) {
            match refs_json(item) {
                Some(json) => self.multica.set_metadata(&issue.id, REFS_KEY, &json)?,
                None => self.multica.delete_metadata(&issue.id, REFS_KEY)?,
            }
        }
        if fields.contains(&Field::PlannedScopes) {
            planned_scopes::declare(
                self.multica,
                issue,
                scopes.cloned().unwrap_or_default(),
                self.now,
            )?;
        }
        Ok(())
    }
}

/// How far the sub-issues of an item's issue have got.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SubIssues {
    /// It has none, or it records a branch and is the work itself.
    None,
    /// Some are not finished.
    Open,
    /// All are finished; it is closed in this status.
    Finished(StatusKey),
}

/// How far the work `issue` was broken into has got: the sub-issues of an issue that records no
/// branch, as an issue that records one is the work itself.
fn sub_issues_finished(
    multica: &Multica,
    catalog: &StatusCatalog,
    issue: &Issue,
) -> Result<SubIssues, MulticaError> {
    if records_branch(issue) {
        return Ok(SubIssues::None);
    }
    let sub_issues = multica.sub_issues(&issue.id)?;
    if sub_issues.is_empty() {
        return Ok(SubIssues::None);
    }
    let categories: Vec<Option<&StatusCategory>> = sub_issues
        .iter()
        .map(|sub_issue| catalog.category(&sub_issue.status))
        .collect();
    Ok(
        if categories.iter().all(|category| {
            matches!(
                category,
                Some(StatusCategory::Done | StatusCategory::Closed)
            )
        }) {
            SubIssues::Finished(if categories.contains(&Some(&StatusCategory::Done)) {
                StatusKey::done()
            } else {
                StatusKey::cancelled()
            })
        } else {
            SubIssues::Open
        },
    )
}

/// The status the unfinished `issue` of an item the roadmap no longer plans closes in now that its
/// work may have ended: `done` or `cancelled` once every sub-issue it was broken into is finished,
/// as a run closes it, so that whichever of the last sub-issue ending and the run comes later
/// closes it. `None` while one is open, or while the issue does not record that its item left,
/// which only a run that read the roadmap can tell.
pub(crate) fn closing_left_item(
    multica: &Multica,
    catalog: &StatusCatalog,
    issue: &Issue,
) -> Result<Option<StatusKey>, MulticaError> {
    if !has_left(issue) || !catalog.unfinished().contains(&issue.status) {
        return Ok(None);
    }
    Ok(match sub_issues_finished(multica, catalog, issue)? {
        SubIssues::Finished(to) => Some(to),
        SubIssues::None | SubIssues::Open => None,
    })
}

/// Whether `issue` records that its item left the roadmap without being done.
fn has_left(issue: &Issue) -> bool {
    issue.metadata.contains_key(LEFT_KEY)
}

/// The note on an issue once the roadmap no longer plans its item `key` and cannot tell whether
/// it was done or dropped. It asks the people following it to close it, or, when
/// `sub_issues_open`, says it closes once its open sub-issues finish. It opens with `/note`, so it
/// starts no agent's run. It says the issue is reopened if the key comes back when `reopens`.
fn left_note(key: &str, reopens: bool, sub_issues_open: bool) -> String {
    let mut note = format!(
        "/note 로드맵이 더는 이 항목(`{key}`)을 계획하지 않습니다. 끝났는지 그만두었는지는 로드맵이 알려 주지 않아 이 이슈를 그대로 둡니다. "
    );
    note.push_str(if sub_issues_open {
        "하위 이슈가 모두 끝나면 이 이슈도 닫습니다. 그 전에 닫으려면 끝났으면 `done`으로, 그만두었으면 `cancelled`로 옮겨 주세요."
    } else {
        "끝났으면 `done`으로, 그만두었으면 `cancelled`로 옮겨 주세요."
    });
    if reopens {
        note.push_str(" 닫은 뒤 같은 항목이 로드맵에 다시 오르면 이 이슈를 다시 엽니다.");
    }
    note
}

/// `item`'s refs as its issue records them, or `None` when it has none.
fn refs_json(item: &PlannedItem) -> Option<String> {
    (!item.refs.is_empty())
        .then(|| serde_json::to_string(&item.refs).expect("refs are plain strings"))
}

/// The description of `item`'s issue, as Multica keeps it: what the item is for, then where to
/// change it. Multica drops a description's last line break, so it ends without one.
fn described(item: &PlannedItem) -> String {
    let note = format!(
        "> 로드맵 항목 `{}`입니다. 일이 시작되기 전까지 제목과 설명은 [원본]({})을 따르니, 고칠 것은 원본에서 고치고 의견은 댓글로 남겨 주세요.",
        item.key, item.source
    );
    match item.summary.as_deref().map(str::trim_end) {
        Some(summary) if !summary.is_empty() => format!("{summary}\n\n{note}"),
        _ => note,
    }
}

fn listed_keys<'a>(keys: impl Iterator<Item = &'a IssueKey>) -> String {
    keys.map(AsRef::as_ref).collect::<Vec<&str>>().join(", ")
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Description => "description",
            Self::Refs => "refs",
            Self::PlannedScopes => "planned scopes",
        }
    }
}

/// What a dry run would bring of `fields` to the item, as the end of a sentence.
fn bringing(fields: &[Field]) -> String {
    if fields.is_empty() {
        String::new()
    } else {
        format!(" and bring its {} to the item", fields_listed(fields))
    }
}

/// What a run brought of `fields` to the item, as the end of a sentence.
fn brought(fields: &[Field]) -> String {
    if fields.is_empty() {
        String::new()
    } else {
        format!(", and brought its {} to the item", fields_listed(fields))
    }
}

/// `fields` as a sentence lists them: `title, description and refs`.
fn fields_listed(fields: &[Field]) -> String {
    let names: Vec<&str> = fields.iter().map(|field| field.name()).collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

impl Kept {
    /// How many items' issues could not be kept.
    pub(crate) fn failed(&self) -> usize {
        match self {
            Self::Planned(steps) => steps
                .iter()
                .filter(|(_, step)| matches!(step, Step::Failed(_)))
                .count(),
            Self::Written(did) => did
                .iter()
                .filter(|(_, did)| matches!(did, Did::Failed(_)))
                .count(),
        }
    }
}

/// As the person or the tool that ran it reads it: a line for each item's issue.
impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Planned(steps) if steps.is_empty() => writeln!(
                f,
                "The roadmap plans nothing and Steprail keeps no item of it."
            ),
            Self::Written(did) if did.is_empty() => writeln!(
                f,
                "The roadmap plans nothing and Steprail keeps no item of it."
            ),
            Self::Planned(steps) => {
                writeln!(f, "Nothing was written (--dry-run):")?;
                steps
                    .iter()
                    .try_for_each(|(key, step)| writeln!(f, "`{key}`: {}", Planning(step)))
            }
            Self::Written(did) => did
                .iter()
                .try_for_each(|(key, did)| writeln!(f, "`{key}`: {did}")),
        }
    }
}

/// A step as a dry run says it.
struct Planning<'a>(&'a Step);

impl fmt::Display for Planning<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Step::Create(_) => write!(f, "would create its issue."),
            Step::Align { issue, fields, .. } if fields.is_empty() => {
                write!(f, "{} is as the item says.", issue.key)
            }
            Step::Align { issue, fields, .. } => write!(
                f,
                "would bring the {} of {} to the item.",
                fields_listed(fields),
                issue.key
            ),
            Step::Return {
                issue,
                fields,
                reopen: true,
                ..
            } => write!(
                f,
                "would reopen {}, as the item is on the roadmap again{}.",
                issue.key,
                bringing(fields)
            ),
            Step::Return { issue, fields, .. } => write!(
                f,
                "would take the item, which is on the roadmap again, back onto {}{}.",
                issue.key,
                bringing(fields)
            ),
            Step::Close {
                issue,
                to,
                why: Closing::SubIssuesFinished,
            } => write!(
                f,
                "the roadmap no longer plans it and cannot tell whether it was done or dropped, but every sub-issue of {} is finished: would move it to `{to}`.",
                issue.key
            ),
            Step::Close { issue, to, .. } => write!(f, "would move {} to `{to}`.", issue.key),
            Step::Note { issue, .. } => write!(
                f,
                "the roadmap no longer plans it and cannot tell whether it was done or dropped: would note on {} that people close it.",
                issue.key
            ),
            Step::Told(told) => write!(f, "{told}"),
            Step::Failed(error) => write!(f, "failed: {error}"),
        }
    }
}

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Working(issue) => write!(f, "{issue} records a branch, so its work keeps it."),
            Self::Left {
                issue,
                wanted,
                left,
            } => write!(
                f,
                "the roadmap's answer would move {issue} to `{wanted}`, but{}",
                left.told(issue)
            ),
            Self::Ended { issue, status } => write!(
                f,
                "the roadmap plans it, but {issue} is `{status}`, so no other issue is created: move {issue} back, or take the item off the roadmap."
            ),
            Self::Unknown(issue) => write!(
                f,
                "the roadmap no longer plans it and cannot tell whether it was done or dropped, so {issue} stays as it is."
            ),
        }
    }
}

impl fmt::Display for Did {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Created(issue) => write!(f, "created {issue}."),
            Self::Adopted { issue, fields } if fields.is_empty() => write!(
                f,
                "took up {issue}, an unfinished issue of the project with its title."
            ),
            Self::Adopted { issue, fields } => write!(
                f,
                "took up {issue}, an unfinished issue of the project with its title, and brought its {} to the item.",
                fields_listed(fields)
            ),
            Self::Aligned { issue, fields } if fields.is_empty() => {
                write!(f, "{issue} is as the item says.")
            }
            Self::Aligned { issue, fields } => write!(
                f,
                "brought the {} of {issue} to the item.",
                fields_listed(fields)
            ),
            Self::Returned {
                issue,
                fields,
                reopened: true,
            } => write!(
                f,
                "reopened {issue}, as the item is on the roadmap again{}.",
                brought(fields)
            ),
            Self::Returned { issue, fields, .. } => write!(
                f,
                "took the item, which is on the roadmap again, back onto {issue}{}.",
                brought(fields)
            ),
            Self::Closed {
                issue,
                to,
                why: Closing::SubIssuesFinished,
            } => write!(
                f,
                "the roadmap no longer plans it and cannot tell whether it was done or dropped, but every sub-issue of {issue} is finished: moved it to `{to}`."
            ),
            Self::Closed { issue, to, .. } => write!(f, "moved {issue} to `{to}`."),
            Self::Noted(issue) => write!(
                f,
                "the roadmap no longer plans it and cannot tell whether it was done or dropped, so {issue} stays as it is; a note on it asks people to close it."
            ),
            Self::Told(told) => write!(f, "{told}"),
            Self::Failed(error) => write!(f, "failed: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;
    use crate::work::tests::{BRANCH, Board, git, now};

    /// Declares on the remote's `main` the scopes prefix `unit:` and a roadmap command that keeps
    /// the keys it is given in `tracked` and prints `items`, which each test writes.
    fn declared(board: &Board) {
        let root = board.root.path().display();
        let contract = format!(
            "version = 0\n\n[scopes]\nrun = \"true\"\nprefixes = [\"unit:\"]\n\n[roadmap]\nrun = \"cat > '{root}/tracked'; cat '{root}/items'\"\n"
        );
        git(&board.work, &["switch", "--quiet", "main"]);
        fs::write(board.work.join(RepoContract::FILE), contract).unwrap();
        git(&board.work, &["add", "--all"]);
        git(
            &board.work,
            &[
                "-c",
                "user.name=Someone",
                "-c",
                "user.email=someone@example.com",
                "commit",
                "--quiet",
                "--message",
                "roadmap",
            ],
        );
        git(&board.work, &["push", "--quiet", "origin", "main"]);
        git(&board.work, &["switch", "--quiet", BRANCH]);
    }

    /// Has the roadmap command print `items`, in the format's version.
    fn items(board: &Board, items: &serde_json::Value) {
        let printed = json!({"version": RoadmapItems::VERSION, "items": items});
        fs::write(board.root.path().join("items"), printed.to_string()).unwrap();
    }

    fn planned(key: &str, title: &str) -> serde_json::Value {
        json!({"state": "planned", "key": key, "title": title, "source": format!("https://example.com/roadmap.md#{key}")})
    }

    fn kept(board: &Board, dry_run: bool) -> Result<Kept, RoadmapError> {
        let asked = Asked {
            project: None,
            dry_run,
        };
        run(&board.git, &board.multica, &asked, now())
    }

    fn said(board: &Board) -> String {
        kept(board, false).unwrap().to_string()
    }

    fn tracked_keys(board: &Board) -> String {
        fs::read_to_string(board.root.path().join("tracked")).unwrap()
    }

    #[test]
    fn a_run_creates_the_issues_of_new_items_as_a_dry_run_says_and_a_second_writes_nothing() {
        let board = Board::new();
        declared(&board);
        let mut sign_in = planned("sign-in", "Sign-in");
        sign_in["summary"] = json!("Let people sign in.\n");
        sign_in["scopes"] = json!(["unit:auth"]);
        sign_in["refs"] = json!(["plan-auth"]);
        items(&board, &json!([sign_in, planned("reset", "Reset")]));

        assert_eq!(
            kept(&board, true).unwrap().to_string(),
            "Nothing was written (--dry-run):\n`sign-in`: would create its issue.\n`reset`: would create its issue.\n"
        );
        assert_eq!(board.read(20, "key"), None);

        assert_eq!(
            said(&board),
            "`sign-in`: created APP-20.\n`reset`: created APP-21.\n"
        );
        assert_eq!(tracked_keys(&board), "");
        assert_eq!(
            [
                board.read(20, "title"),
                board.read(20, "status"),
                board.read(20, "description"),
                board.read(20, "meta-steprail.roadmap_item"),
                board.read(20, "meta-steprail.roadmap_refs"),
                board.read(20, "meta-steprail.repository"),
            ],
            [
                Some("Sign-in".to_owned()),
                Some("todo".to_owned()),
                Some("Let people sign in.\n\n> 로드맵 항목 `sign-in`입니다. 일이 시작되기 전까지 제목과 설명은 [원본](https://example.com/roadmap.md#sign-in)을 따르니, 고칠 것은 원본에서 고치고 의견은 댓글로 남겨 주세요.".to_owned()),
                Some("sign-in".to_owned()),
                Some(r#"["plan-auth"]"#.to_owned()),
                Some(board.git.repository().unwrap().as_str().to_owned()),
            ]
        );
        assert!(
            board
                .read(20, "meta-steprail.planned_scopes")
                .is_some_and(|planned| planned.contains("unit:auth"))
        );
        assert_eq!(
            [
                board.read(21, "meta-steprail.roadmap_refs"),
                board.read(21, "meta-steprail.planned_scopes")
            ],
            [None, None]
        );

        let writes = board.writes();
        assert_eq!(
            said(&board),
            "`sign-in`: APP-20 is as the item says.\n`reset`: APP-21 is as the item says.\n"
        );
        assert_eq!(board.writes(), writes);
        assert_eq!(tracked_keys(&board), "reset\nsign-in\n");
    }

    #[test]
    fn an_item_s_issue_follows_it_until_it_records_a_branch_and_only_an_answer_closes_it() {
        let board = Board::new();
        declared(&board);
        let mut sign_in = planned("sign-in", "Sign-in");
        sign_in["scopes"] = json!(["unit:auth"]);
        sign_in["refs"] = json!(["plan-auth"]);
        items(&board, &json!([sign_in, planned("reset", "Reset")]));
        said(&board);
        fs::write(
            board
                .root
                .path()
                .join("issues/issue-21/meta-steprail.branch"),
            "feature/reset",
        )
        .unwrap();

        items(
            &board,
            &json!([
                planned("sign-in", "Sign-in form"),
                planned("reset", "Reset password")
            ]),
        );
        assert_eq!(
            said(&board),
            "`sign-in`: brought the title, refs and planned scopes of APP-20 to the item.\n`reset`: APP-21 records a branch, so its work keeps it.\n"
        );
        assert_eq!(
            [
                board.read(20, "title"),
                board.read(20, "meta-steprail.roadmap_refs"),
                board.read(20, "meta-steprail.planned_scopes"),
                board.read(21, "title"),
            ],
            [
                Some("Sign-in form".to_owned()),
                None,
                None,
                Some("Reset".to_owned())
            ]
        );

        // An answer left out, or a scope outside the contract's prefixes, writes nothing.
        let writes = board.writes();
        let mut outside = planned("sign-in", "Sign-in form");
        outside["scopes"] = json!(["api:auth"]);
        items(&board, &json!([outside]));
        let refused = kept(&board, false).unwrap_err().to_string();
        assert!(
            refused.contains("`reset` was given as a tracked key but is not answered")
                && refused.contains("`sign-in`: the contract at the base commit does not accept the planned scopes `api:auth`"),
            "{refused}"
        );
        assert_eq!(board.writes(), writes);

        items(
            &board,
            &json!([{"state": "done", "key": "sign-in"}, {"state": "dropped", "key": "reset"}]),
        );
        assert_eq!(
            said(&board),
            "`sign-in`: moved APP-20 to `done`.\n`reset`: moved APP-21 to `cancelled`.\n"
        );

        items(&board, &json!([planned("sign-in", "Sign-in form")]));
        assert_eq!(
            said(&board),
            "`sign-in`: the roadmap plans it, but APP-20 is `done`, so no other issue is created: move APP-20 back, or take the item off the roadmap.\n"
        );
        assert_eq!(board.read(22, "key"), None);
    }

    #[test]
    fn an_item_takes_up_the_one_unfinished_issue_with_its_title_that_keeps_nothing_else() {
        let board = Board::new();
        declared(&board);
        // What a run stopped before it recorded the item leaves: an issue with the item's title.
        board.issue(7, "todo", None);
        // An issue that keeps another item, and one whose answer the roadmap does not know.
        board.issue(8, "todo", None);
        let other = board.root.path().join("issues/issue-8");
        fs::write(other.join("title"), "Reset").unwrap();
        fs::write(other.join("meta-steprail.roadmap_item"), "recover").unwrap();
        fs::write(
            other.join("meta-steprail.repository"),
            board.git.repository().unwrap().as_str(),
        )
        .unwrap();
        items(
            &board,
            &json!([planned("sign-in", "Sign-in"), planned("reset", "Reset"), {"state": "unknown", "key": "recover"}]),
        );

        let kept = kept(&board, false).unwrap();
        assert_eq!(kept.failed(), 1);
        let lines: Vec<String> = kept.to_string().lines().map(str::to_owned).collect();
        assert_eq!(
            lines[0],
            "`sign-in`: took up APP-7, an unfinished issue of the project with its title, and brought its description to the item."
        );
        assert!(
            lines[1].starts_with("`reset`: failed: ")
                && lines[1].contains("Active duplicate issue exists: APP-8 Reset"),
            "{}",
            lines[1]
        );
        assert_eq!(
            lines[2],
            "`recover`: the roadmap no longer plans it and cannot tell whether it was done or dropped, so APP-8 stays as it is; a note on it asks people to close it."
        );
        assert_eq!(
            [
                board.read(7, "meta-steprail.roadmap_item"),
                board.read(8, "meta-steprail.roadmap_item"),
                board.read(20, "key"),
            ],
            [Some("sign-in".to_owned()), Some("recover".to_owned()), None]
        );
    }

    #[test]
    fn an_item_that_leaves_undone_is_told_once_and_its_key_coming_back_takes_its_issue_up_again() {
        let board = Board::new();
        declared(&board);
        let all = |b: &str| {
            json!([
                planned("a", "Alpha"),
                planned("b", b),
                planned("c", "Gamma"),
                planned("d", "Delta")
            ])
        };
        items(&board, &all("Beta"));
        said(&board);
        fs::write(
            board
                .root
                .path()
                .join("issues/issue-23/meta-steprail.branch"),
            "feature/delta",
        )
        .unwrap();
        let left = |number| board.read(number, "meta-steprail.roadmap_left");
        let noted = |number, n| board.read(number, &format!("comment-{n}"));

        items(
            &board,
            &json!([
                {"state": "unknown", "key": "a"},
                {"state": "unknown", "key": "b"},
                {"state": "dropped", "key": "c"},
                {"state": "dropped", "key": "d"}
            ]),
        );
        assert_eq!(
            said(&board),
            "`a`: the roadmap no longer plans it and cannot tell whether it was done or dropped, so APP-20 stays as it is; a note on it asks people to close it.\n\
             `b`: the roadmap no longer plans it and cannot tell whether it was done or dropped, so APP-21 stays as it is; a note on it asks people to close it.\n\
             `c`: moved APP-22 to `cancelled`.\n\
             `d`: moved APP-23 to `cancelled`.\n"
        );
        assert_eq!(
            noted(20, 1).as_deref(),
            Some(
                "/note 로드맵이 더는 이 항목(`a`)을 계획하지 않습니다. 끝났는지 그만두었는지는 로드맵이 알려 주지 않아 이 이슈를 그대로 둡니다. 끝났으면 `done`으로, 그만두었으면 `cancelled`로 옮겨 주세요. 닫은 뒤 같은 항목이 로드맵에 다시 오르면 이 이슈를 다시 엽니다."
            )
        );
        let at = Some(now().to_string());
        assert_eq!(
            [left(20), left(21), left(22), left(23)],
            [at.clone(), at.clone(), at.clone(), at.clone()]
        );

        // Told once: a second run with the same answers writes nothing.
        let writes = board.writes();
        assert_eq!(
            said(&board),
            "`a`: the roadmap no longer plans it and cannot tell whether it was done or dropped, so APP-20 stays as it is.\n\
             `b`: the roadmap no longer plans it and cannot tell whether it was done or dropped, so APP-21 stays as it is.\n"
        );
        assert_eq!((board.writes(), noted(20, 2)), (writes, None));

        // People closed APP-20 as done, though they could not tell either; the items come back.
        fs::write(board.root.path().join("issues/issue-20/status"), "done").unwrap();
        items(&board, &all("Beta again"));
        assert_eq!(
            said(&board),
            "`a`: reopened APP-20, as the item is on the roadmap again.\n\
             `b`: took the item, which is on the roadmap again, back onto APP-21, and brought its title to the item.\n\
             `c`: reopened APP-22, as the item is on the roadmap again.\n\
             `d`: the roadmap plans it, but APP-23 is `cancelled`, so no other issue is created: move APP-23 back, or take the item off the roadmap.\n"
        );
        assert_eq!(
            [
                board.read(20, "status"),
                board.read(21, "title"),
                board.read(22, "status"),
                board.read(23, "status"),
            ],
            [
                Some("todo".to_owned()),
                Some("Beta again".to_owned()),
                Some("todo".to_owned()),
                Some("cancelled".to_owned()),
            ]
        );
        assert_eq!(
            [left(20), left(21), left(22), left(23)],
            [None, None, None, at]
        );
        assert_eq!(board.read(24, "key"), None);
    }

    #[test]
    fn an_item_the_roadmap_cannot_answer_closes_once_every_sub_issue_of_it_is_finished() {
        let board = Board::new();
        declared(&board);
        items(
            &board,
            &json!([
                planned("p", "Package"),
                planned("q", "Queue"),
                planned("r", "Rest")
            ]),
        );
        said(&board);
        let under = |number, status, parent| {
            board.issue(number, status, None);
            fs::write(
                board
                    .root
                    .path()
                    .join(format!("issues/issue-{number}/parent")),
                parent,
            )
            .unwrap();
        };
        under(30, "in_progress", "issue-20");
        under(31, "done", "issue-20");
        under(32, "cancelled", "issue-21");
        let unknown = json!([
            {"state": "unknown", "key": "p"},
            {"state": "unknown", "key": "q"},
            {"state": "unknown", "key": "r"}
        ]);
        items(&board, &unknown);
        assert_eq!(
            said(&board),
            "`p`: the roadmap no longer plans it and cannot tell whether it was done or dropped, so APP-20 stays as it is; a note on it asks people to close it.\n\
             `q`: the roadmap no longer plans it and cannot tell whether it was done or dropped, but every sub-issue of APP-21 is finished: moved it to `cancelled`.\n\
             `r`: the roadmap no longer plans it and cannot tell whether it was done or dropped, so APP-22 stays as it is; a note on it asks people to close it.\n"
        );
        assert!(
            board
                .read(20, "comment-1")
                .is_some_and(|note| note.contains("하위 이슈가 모두 끝나면 이 이슈도 닫습니다.")),
            "{:?}",
            board.read(20, "comment-1")
        );
        assert!(
            board
                .read(22, "comment-1")
                .is_some_and(|note| !note.contains("하위 이슈")),
            "{:?}",
            board.read(22, "comment-1")
        );

        // The last open sub-issue of APP-20 finishes; the noted APP-22 stays for people to close.
        fs::write(board.root.path().join("issues/issue-30/status"), "done").unwrap();
        assert_eq!(
            said(&board),
            "`p`: the roadmap no longer plans it and cannot tell whether it was done or dropped, but every sub-issue of APP-20 is finished: moved it to `done`.\n\
             `r`: the roadmap no longer plans it and cannot tell whether it was done or dropped, so APP-22 stays as it is.\n"
        );
        let at = Some(now().to_string());
        assert_eq!(
            [
                board.read(20, "status"),
                board.read(21, "status"),
                board.read(22, "status"),
                board.read(20, "meta-steprail.roadmap_left"),
                board.read(21, "meta-steprail.roadmap_left"),
            ],
            [
                Some("done".to_owned()),
                Some("cancelled".to_owned()),
                Some("todo".to_owned()),
                at.clone(),
                at,
            ]
        );
    }
}
