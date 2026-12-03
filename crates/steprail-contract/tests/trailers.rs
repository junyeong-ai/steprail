//! The trailers a commit gets, and the schema tools that check commit messages read.

use steprail_contract::{ApprovalTrailers, ApprovingMember, PlanRevisionTrailers, StepTrailers};

#[test]
fn a_local_session_commit_names_its_issue_only() {
    let trailers = StepTrailers {
        issue: "01a22502-a6e7-7212-833f-8abf655321e4".to_owned(),
        issue_key: "APP-12".to_owned(),
        plan_revision: None,
        run: None,
    };
    assert_eq!(
        trailers.lines(),
        [
            "Steprail-Issue: 01a22502-a6e7-7212-833f-8abf655321e4",
            "Steprail-Issue-Key: APP-12"
        ]
    );
}

#[test]
fn a_run_commit_under_an_approved_plan_names_the_revision_its_approval_and_the_run() {
    let approved = |name: Option<&str>| StepTrailers {
        issue: "issue-id".to_owned(),
        issue_key: "APP-12".to_owned(),
        plan_revision: Some(PlanRevisionTrailers {
            comment: "comment-id".to_owned(),
            number: 2,
            approval: Some(ApprovalTrailers {
                by: ApprovingMember {
                    name: name.map(str::to_owned),
                    user: "user-id".to_owned(),
                },
                at: "2026-12-03T10:00:00Z".parse().unwrap(),
                activity: "activity-id".to_owned(),
            }),
        }),
        run: Some("run-id".to_owned()),
    };
    assert_eq!(
        approved(Some(" Lee\n <Su> ")).lines(),
        [
            "Steprail-Issue: issue-id",
            "Steprail-Issue-Key: APP-12",
            "Steprail-Plan-Revision: comment-id",
            "Steprail-Plan-Revision-Number: 2",
            "Steprail-Approved-By: Lee Su <user-id>",
            "Steprail-Approved-At: 2026-12-03T10:00:00Z",
            "Steprail-Approval: activity-id",
            "Steprail-Run: run-id"
        ]
    );
    for nameless in [None, Some(" "), Some("<>")] {
        assert!(
            approved(nameless)
                .lines()
                .contains(&"Steprail-Approved-By: <user-id>".to_owned())
        );
    }
}

#[test]
fn the_schema_keys_are_the_trailer_keys() {
    let schema = serde_json::to_value(StepTrailers::schema()).unwrap();
    let mut keys: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    let mut expected = [
        StepTrailers::ISSUE,
        StepTrailers::ISSUE_KEY,
        StepTrailers::PLAN_REVISION,
        StepTrailers::PLAN_REVISION_NUMBER,
        StepTrailers::APPROVED_BY,
        StepTrailers::APPROVED_AT,
        StepTrailers::APPROVAL,
        StepTrailers::RUN,
    ];
    expected.sort_unstable();
    assert_eq!(keys, expected);
    assert_eq!(
        schema["required"],
        serde_json::json!([StepTrailers::ISSUE, StepTrailers::ISSUE_KEY])
    );
    assert_eq!(
        schema["properties"][StepTrailers::PLAN_REVISION_NUMBER]["type"],
        "string"
    );
    assert_eq!(
        schema["dependentRequired"][StepTrailers::APPROVAL],
        serde_json::json!([
            StepTrailers::PLAN_REVISION,
            StepTrailers::APPROVED_BY,
            StepTrailers::APPROVED_AT
        ])
    );
}
