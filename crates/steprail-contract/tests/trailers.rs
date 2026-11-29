//! The trailers a commit gets, and the schema tools that check commit messages read.

use steprail_contract::StepTrailers;

#[test]
fn a_local_session_commit_names_its_issue_only() {
    let trailers = StepTrailers {
        issue: "01a22502-a6e7-7212-833f-8abf655321e4".to_owned(),
        plan_revision: None,
        run: None,
    };
    assert_eq!(
        trailers.lines(),
        ["Steprail-Issue: 01a22502-a6e7-7212-833f-8abf655321e4"]
    );
}

#[test]
fn a_run_commit_under_a_plan_names_the_plan_revision_and_the_run() {
    let trailers = StepTrailers {
        issue: "issue-id".to_owned(),
        plan_revision: Some("comment-id".to_owned()),
        run: Some("run-id".to_owned()),
    };
    assert_eq!(
        trailers.lines(),
        [
            "Steprail-Issue: issue-id",
            "Steprail-Plan-Revision: comment-id",
            "Steprail-Run: run-id"
        ]
    );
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
    assert_eq!(
        keys,
        [
            StepTrailers::ISSUE,
            StepTrailers::PLAN_REVISION,
            StepTrailers::RUN
        ]
    );
    assert_eq!(schema["required"], serde_json::json!([StepTrailers::ISSUE]));
}
