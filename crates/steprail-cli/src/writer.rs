//! The writer: the identity the step tools write as, and whether it may write an issue's branch.
//! Multica's assignment says who works on an issue, so only the issue's assignee writes its branch,
//! or, for an issue assigned to a squad, one of the squad's members, its leader included. A
//! finished issue's branch takes no writer. Multica keeps runs going when their issue is
//! reassigned or cancelled, so the step tools ask before each write rather than once.

use std::fmt;

use steprail_multica::{
    AgentId, Assignee, Issue, IssueKey, Multica, MulticaError, SquadMember, StatusCatalog,
    StatusKey, UserId,
};

/// The identity the step tools write to Multica and the issue branch as, whose own moves approve
/// nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Writer {
    /// A Multica run's agent, through the run token.
    Agent(AgentId),
    /// The person who opened a local session, as `multica` is signed in.
    Member(UserId),
}

/// Why a writer may not write an issue's branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Barred {
    /// The issue is in this status, which is not one of unfinished work: finished, dropped, or one
    /// the workspace's catalog does not list.
    Finished(StatusKey),
    /// Nobody is assigned the issue.
    Unassigned,
    /// The issue is assigned elsewhere: to another person, another agent, or a squad the writer is
    /// not a member of.
    AssignedElsewhere(Assignee),
}

impl Writer {
    /// Whether this writer may write `issue`'s branch now, against `catalog`, reading the members
    /// of the squad the issue is assigned to when it is.
    pub(crate) fn may_write(
        &self,
        multica: &Multica,
        issue: &Issue,
        catalog: &StatusCatalog,
    ) -> Result<Result<(), Barred>, MulticaError> {
        let members = match &issue.assignee {
            Some(Assignee::Squad(squad)) if catalog.unfinished().contains(&issue.status) => {
                multica.squad_members(squad)?
            }
            _ => Vec::new(),
        };
        Ok(self.judge(issue, catalog, &members))
    }

    /// Whether this writer may write `issue`'s branch, given `members`, those of the squad the
    /// issue is assigned to, when it is.
    fn judge(
        &self,
        issue: &Issue,
        catalog: &StatusCatalog,
        members: &[SquadMember],
    ) -> Result<(), Barred> {
        if !catalog.unfinished().contains(&issue.status) {
            return Err(Barred::Finished(issue.status.clone()));
        }
        let Some(assignee) = &issue.assignee else {
            return Err(Barred::Unassigned);
        };
        let writes = match (assignee, self) {
            (Assignee::Agent(agent), Self::Agent(writer)) => agent == writer,
            (Assignee::Member(user), Self::Member(writer)) => user == writer,
            (Assignee::Squad(_), _) => members.iter().any(|member| self.is(member)),
            _ => false,
        };
        if writes {
            Ok(())
        } else {
            Err(Barred::AssignedElsewhere(assignee.clone()))
        }
    }

    fn is(&self, member: &SquadMember) -> bool {
        match (member, self) {
            (SquadMember::Agent(agent), Self::Agent(writer)) => agent == writer,
            (SquadMember::Member(user), Self::Member(writer)) => user == writer,
            _ => false,
        }
    }
}

/// What a session or a run is told when it may not write `key`'s branch, and what can change that:
/// a local session's person assigns the issue to themselves, while a run says what it found in a
/// comment. The assignee goes by `named`, its name in Multica, or by its id when that could not be
/// read.
pub(crate) struct BarredFrom<'a> {
    pub(crate) key: &'a IssueKey,
    pub(crate) barred: &'a Barred,
    pub(crate) named: Option<&'a str>,
    pub(crate) in_run: bool,
}

impl fmt::Display for BarredFrom<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = self.key;
        let named =
            |id: &dyn fmt::Display| self.named.map_or_else(|| id.to_string(), str::to_owned);
        match self.barred {
            Barred::Finished(status) => {
                return write!(
                    f,
                    "{key} is `{status}`, which is not a status of unfinished work, so nothing is written on its \
                     branch; to have more written there, a person moves it back to one"
                );
            }
            Barred::Unassigned => write!(f, "{key} is assigned to nobody")?,
            Barred::AssignedElsewhere(Assignee::Member(user)) => {
                write!(f, "{key} is assigned to the member {}", named(user))?;
            }
            Barred::AssignedElsewhere(Assignee::Agent(agent)) => {
                write!(f, "{key} is assigned to the agent {}", named(agent))?;
            }
            Barred::AssignedElsewhere(Assignee::Squad(squad)) => {
                write!(f, "{key} is assigned to the squad {}, which ", named(squad))?;
                f.write_str(if self.in_run {
                    "this run's agent is not a member of"
                } else {
                    "the signed-in member is not a member of"
                })?;
            }
            Barred::AssignedElsewhere(Assignee::Other(kind)) => {
                write!(f, "{key} is assigned to a {kind}")?;
            }
        }
        if self.in_run {
            write!(
                f,
                ", and only its assignee writes its branch, so this run commits and pushes nothing there: say \
                 what you found in a comment; for this agent to change the code, a person assigns it {key} \
                 or a sub-issue"
            )
        } else {
            write!(
                f,
                ", and only its assignee writes its branch, so this session commits and pushes nothing there: \
                 tell the person, who decides; to work on it here, they assign it to themselves, as \
                 `multica issue assign {key} --to <their name>` does, which also keeps the runs of whoever \
                 had it from writing"
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use steprail_multica::{IssueId, Priority, SquadId, StatusCategory};

    use super::*;

    fn issue(status: &str, assignee: Option<Assignee>) -> Issue {
        Issue {
            id: IssueId::from("issue-9"),
            key: IssueKey::from("APP-12"),
            number: steprail_multica::IssueNumber::from(12),
            title: "Sign-in".to_owned(),
            description: String::new(),
            status: StatusKey::from(status),
            project: None,
            priority: Priority::None,
            assignee,
            parent: None,
            stage: None,
            blockers: Vec::new(),
            dependents: None,
            last_activity_at: None,
            metadata: std::collections::BTreeMap::new(),
        }
    }

    fn catalog() -> StatusCatalog {
        [
            ("todo", StatusCategory::Unstarted),
            ("in_progress", StatusCategory::Started),
            ("done", StatusCategory::Done),
            ("cancelled", StatusCategory::Closed),
        ]
        .into_iter()
        .map(|(key, category)| (StatusKey::from(key), category))
        .collect()
    }

    #[test]
    fn only_the_assignee_or_a_member_of_its_squad_writes_an_unfinished_issue() {
        let catalog = catalog();
        let agent = Writer::Agent(AgentId::from("agent-1"));
        let person = Writer::Member(UserId::from("lee"));
        let to_agent = issue(
            "in_progress",
            Some(Assignee::Agent(AgentId::from("agent-1"))),
        );
        assert_eq!(agent.judge(&to_agent, &catalog, &[]), Ok(()));
        assert_eq!(
            person.judge(&to_agent, &catalog, &[]),
            Err(Barred::AssignedElsewhere(Assignee::Agent(AgentId::from(
                "agent-1"
            ))))
        );
        let to_lee = issue("todo", Some(Assignee::Member(UserId::from("lee"))));
        assert_eq!(person.judge(&to_lee, &catalog, &[]), Ok(()));
        assert!(agent.judge(&to_lee, &catalog, &[]).is_err());

        let squad = Assignee::Squad(SquadId::from("squad-1"));
        let to_squad = issue("in_progress", Some(squad.clone()));
        let members = [
            SquadMember::Agent(AgentId::from("leader")),
            SquadMember::Agent(AgentId::from("agent-1")),
            SquadMember::Member(UserId::from("lee")),
        ];
        assert_eq!(agent.judge(&to_squad, &catalog, &members), Ok(()));
        assert_eq!(person.judge(&to_squad, &catalog, &members), Ok(()));
        assert_eq!(
            Writer::Agent(AgentId::from("agent-2")).judge(&to_squad, &catalog, &members),
            Err(Barred::AssignedElsewhere(squad))
        );

        assert_eq!(
            person.judge(&issue("todo", None), &catalog, &[]),
            Err(Barred::Unassigned)
        );
        for finished in ["done", "cancelled"] {
            assert_eq!(
                agent.judge(
                    &issue(finished, Some(Assignee::Agent(AgentId::from("agent-1")))),
                    &catalog,
                    &[]
                ),
                Err(Barred::Finished(StatusKey::from(finished)))
            );
        }
    }
}
