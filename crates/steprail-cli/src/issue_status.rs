//! The status the step tools keep a local session's issue in, by the rule Multica gives a run's
//! agent: `in_progress` while the issue's work is being done, `in_review` once it is handed over
//! for acceptance. A run's agent keeps its issue's status itself, from Multica's brief.

use steprail_multica::{IssueKey, StatusCatalog, StatusCategory, StatusKey};

/// What keeping an issue in a status asks of the step tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Keep {
    /// The issue is in that status already.
    Already,
    /// The issue moves there.
    Move,
    /// The issue stays where it is.
    Left(Left),
}

/// Why the step tools leave an issue's status where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Left {
    /// It is in backlog: a member's move out of it approves a plan, and otherwise a person parked it.
    Backlog,
    /// Its project follows a workflow of its own, whose statuses mean what that workflow says.
    Workflow(StatusKey),
    /// It is finished or dropped.
    Ended(StatusKey),
    /// It is in a status the workspace's catalog does not hold.
    Unknown(StatusKey),
}

/// What keeping an issue that is in `current` in `wanted` asks for, in a workspace whose statuses
/// `catalog` holds, when its project does or does not follow a workflow of its own.
pub(crate) fn keep(
    current: &StatusKey,
    wanted: &StatusKey,
    catalog: &StatusCatalog,
    follows_workflow: bool,
) -> Keep {
    if current == wanted {
        return Keep::Already;
    }
    if current.is_backlog() {
        return Keep::Left(Left::Backlog);
    }
    if follows_workflow {
        return Keep::Left(Left::Workflow(current.clone()));
    }
    match catalog.category(current) {
        Some(StatusCategory::Unstarted | StatusCategory::Started) => Keep::Move,
        Some(StatusCategory::Done | StatusCategory::Closed) => {
            Keep::Left(Left::Ended(current.clone()))
        }
        Some(StatusCategory::Other(_)) | None => Keep::Left(Left::Unknown(current.clone())),
    }
}

impl Left {
    /// What the agent is told of the issue `key` it stays.
    pub(crate) fn told(&self, key: &IssueKey) -> String {
        match self {
            Self::Backlog => {
                format!(" {key} stays in `backlog`: moving it out is a member's to make.")
            }
            Self::Workflow(status) => format!(
                " {key} stays in `{status}`: its project follows a workflow of its own, so move it as that workflow says."
            ),
            Self::Ended(status) => format!(" {key} stays in `{status}`, which ends its work."),
            Self::Unknown(status) => format!(
                " {key} stays in `{status}`, a status the workspace's catalog does not hold."
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> StatusCatalog {
        [
            ("backlog", StatusCategory::Unstarted),
            ("todo", StatusCategory::Unstarted),
            ("in_progress", StatusCategory::Started),
            ("in_review", StatusCategory::Started),
            ("blocked", StatusCategory::Started),
            ("done", StatusCategory::Done),
            ("cancelled", StatusCategory::Closed),
        ]
        .into_iter()
        .map(|(key, category)| (StatusKey::from(key), category))
        .collect()
    }

    fn kept(current: &str, wanted: &StatusKey, follows_workflow: bool) -> Keep {
        keep(
            &StatusKey::from(current),
            wanted,
            &catalog(),
            follows_workflow,
        )
    }

    #[test]
    fn unfinished_work_moves_to_where_it_stands_and_stays_once_there() {
        let working = StatusKey::in_progress();
        let handed_over = StatusKey::in_review();
        for current in ["todo", "in_review", "blocked"] {
            assert_eq!(kept(current, &working, false), Keep::Move, "{current}");
        }
        assert_eq!(kept("in_progress", &handed_over, false), Keep::Move);
        assert_eq!(kept("in_progress", &working, false), Keep::Already);
        assert_eq!(kept("in_review", &handed_over, true), Keep::Already);
    }

    #[test]
    fn backlog_a_project_s_own_workflow_and_ended_work_are_left_where_they_are() {
        let working = StatusKey::in_progress();
        assert_eq!(
            kept("backlog", &working, false),
            Keep::Left(Left::Backlog),
            "a member's move out of backlog approves a plan"
        );
        assert_eq!(kept("backlog", &working, true), Keep::Left(Left::Backlog));
        assert_eq!(
            kept("todo", &working, true),
            Keep::Left(Left::Workflow(StatusKey::todo()))
        );
        assert_eq!(
            kept("done", &working, false),
            Keep::Left(Left::Ended(StatusKey::from("done")))
        );
        assert_eq!(
            kept("cancelled", &StatusKey::in_review(), false),
            Keep::Left(Left::Ended(StatusKey::cancelled()))
        );
        assert_eq!(
            kept("triage", &working, false),
            Keep::Left(Left::Unknown(StatusKey::from("triage")))
        );
    }
}
