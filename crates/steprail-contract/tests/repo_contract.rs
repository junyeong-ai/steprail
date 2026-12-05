//! What a maintainer meets when `steprail.toml` is right, and when it is wrong.

use steprail_contract::{
    Approver, ChangedSources, CheckWhen, ContractError, RepoContract, SnapshotPaths,
};

const FULL: &str = r#"
version = 0

[[setup]]
run = "pnpm install --frozen-lockfile"
timeout = "20m"

[[setup]]
run = "cargo fetch"

[[writable]]
path = "~/Library/pnpm/store/"

[[writable]]
path = "/opt/cache"

[[checks]]
name = "unit-tests"
run = "cargo test"
timeout = "30m"

[[checks]]
name = "lint"
run = "cargo clippy -- -D warnings"

[approval]
plan = "another_member"

[requirements]
run = "scripts/requirement-sources"
on_change = "refuse"

[scopes]
run = "scripts/scopes"
timeout = "30s"
prefixes = ["api:", "unit:payments/"]

[snapshot]
paths = "withheld"
"#;

#[test]
fn a_contract_reads_with_its_defaults() {
    let contract = RepoContract::parse(FULL).unwrap();
    let setup: Vec<(&str, u64)> = contract
        .setup
        .iter()
        .map(|command| {
            (
                command.run.as_ref(),
                command.timeout.duration().as_secs().unsigned_abs(),
            )
        })
        .collect();
    assert_eq!(
        setup,
        [
            ("pnpm install --frozen-lockfile", 1200),
            ("cargo fetch", 600)
        ]
    );
    let writable: Vec<&str> = contract
        .writable
        .iter()
        .map(|writable| writable.path.as_ref())
        .collect();
    assert_eq!(writable, ["~/Library/pnpm/store", "/opt/cache"]);
    let checks: Vec<(&str, u64)> = contract
        .checks
        .iter()
        .map(|check| {
            (
                check.name.as_ref(),
                check.timeout.duration().as_secs().unsigned_abs(),
            )
        })
        .collect();
    assert_eq!(checks, [("unit-tests", 1800), ("lint", 600)]);
    assert_eq!(contract.approval.plan, Some(Approver::AnotherMember));
    let requirements = contract.requirements.unwrap();
    assert_eq!(
        (
            requirements.run.as_ref(),
            requirements.timeout.duration().as_secs().unsigned_abs(),
            requirements.on_change
        ),
        ("scripts/requirement-sources", 600, ChangedSources::Refuse)
    );
    let scopes = contract.scopes.unwrap();
    assert_eq!(
        (
            scopes.run.as_ref(),
            scopes.timeout.duration().as_secs().unsigned_abs()
        ),
        ("scripts/scopes", 30)
    );
    let accepted: Vec<bool> = [
        "api:orders",
        "unit:payments/refunds",
        "unit:billing/x",
        "orders",
    ]
    .into_iter()
    .map(|scope| scopes.accepts(scope))
    .collect();
    assert_eq!(accepted, [true, true, false, false]);
    assert_eq!(contract.snapshot.paths, SnapshotPaths::Withheld);

    let bare = RepoContract::parse("version = 0").unwrap();
    assert!(bare.setup.is_empty() && bare.writable.is_empty() && bare.checks.is_empty());
    assert_eq!(
        (bare.approval.plan, bare.requirements, bare.scopes),
        (None, None, None)
    );
    assert_eq!(bare.snapshot.paths, SnapshotPaths::Listed);
    let open = RepoContract::parse("version = 0\n[scopes]\nrun = \"scripts/scopes\"\n").unwrap();
    assert!(open.scopes.unwrap().accepts("anything:at-all"));
    let reported = RepoContract::parse("version = 0\n[requirements]\nrun = \"true\"\n").unwrap();
    assert_eq!(
        reported.requirements.unwrap().on_change,
        ChangedSources::Report
    );
}

#[test]
fn the_version_is_judged_before_the_keys_a_newer_one_may_add() {
    assert!(matches!(
        RepoContract::parse("version = 1\n[review]\nquorum = 2\n"),
        Err(ContractError::UnsupportedVersion { found: 1, reads: 0 })
    ));
    for text in ["[[setup]]\nrun = \"make\"\n", "version = \"0\""] {
        assert!(
            matches!(
                RepoContract::parse(text),
                Err(ContractError::MissingVersion { reads: 0 })
            ),
            "{text}"
        );
    }
}

#[test]
fn a_bad_value_is_refused_where_it_is() {
    for (text, expected) in [
        (FULL.replace("cargo fetch", " "), "`run` is blank"),
        (FULL.replace("unit-tests", "Unit_Tests"), "is not a name"),
        (FULL.replace("\"lint\"", "\"lint-\""), "is not a name"),
        (FULL.replace("20m", "20"), "is not a duration with units"),
        (FULL.replace("20m", "0s"), "is not positive"),
        (format!("{FULL}retries = 2\n"), "unknown field `retries`"),
        (
            FULL.replace("another_member", "anyone"),
            "unknown variant `anyone`",
        ),
        (
            FULL.replace("\"withheld\"", "\"hidden\""),
            "unknown variant `hidden`",
        ),
        (
            FULL.replace(
                "run = \"cargo test\"",
                "run = \"cargo test\"\nwhen = \"push\"",
            ),
            "unknown variant `push`",
        ),
        (writable("cache"), "it is relative"),
        (writable("~"), "the whole home directory"),
        (writable("~/"), "the whole home directory"),
        (writable("/"), "the whole file system"),
        (writable("~/.cache/*"), "it is a pattern"),
        (writable("~/.cache/../.ssh"), "`..` component"),
        (writable("~/.cache//pnpm"), "empty, `.` or `..` component"),
        (writable("~\\.cache"), "it is relative"),
        (writable("~/.cache\\pnpm"), "holds `\\`"),
    ] {
        let error = RepoContract::parse(&text).unwrap_err();
        assert!(matches!(error, ContractError::Syntax(_)), "{error}");
        let message = error.to_string();
        assert!(message.contains(expected), "{expected}: {message}");
        assert!(message.contains("line"), "no location in: {message}");
    }
}

#[test]
fn a_check_may_run_only_before_the_pull_request_the_contract_opens() {
    let contract = RepoContract::parse(&format!(
        "{FULL}[[checks]]\nname = \"e2e\"\nrun = \"npm run e2e\"\nwhen = \"pull_request\"\n[pull_request]\nrun = \"gh pr create --fill\"\ntimeout = \"2m\"\n"
    ))
    .unwrap();
    let when: Vec<(&str, CheckWhen)> = contract
        .checks
        .iter()
        .map(|check| (check.name.as_ref(), check.when))
        .collect();
    assert_eq!(
        when,
        [
            ("unit-tests", CheckWhen::Step),
            ("lint", CheckWhen::Step),
            ("e2e", CheckWhen::PullRequest)
        ]
    );
    let command = contract.pull_request.unwrap();
    assert_eq!(
        (
            command.run.as_ref(),
            command.timeout.duration().as_secs().unsigned_abs()
        ),
        ("gh pr create --fill", 120)
    );
    assert!(
        RepoContract::parse("version = 0")
            .unwrap()
            .pull_request
            .is_none()
    );

    let Err(ContractError::Invalid(problems)) = RepoContract::parse(
        "version = 0\n[[checks]]\nname = \"e2e\"\nrun = \"npm run e2e\"\nwhen = \"pull_request\"\n",
    ) else {
        panic!("a check that never runs was accepted");
    };
    assert_eq!(
        problems,
        ["check `e2e` runs only before a pull request, but no `[pull_request]` command opens one"]
    );
}

#[test]
fn scope_prefixes_that_could_accept_nothing_or_no_scope_are_refused() {
    let scopes = |prefixes: &str| {
        RepoContract::parse(&format!(
            "version = 0\n[scopes]\nrun = \"scripts/scopes\"\nprefixes = {prefixes}\n"
        ))
    };
    let Err(ContractError::Invalid(problems)) = scopes("[]") else {
        panic!("an empty list of prefixes was accepted");
    };
    assert_eq!(
        problems,
        [
            "`scopes.prefixes` lists no prefix, so no scope could be published; list the prefixes scopes may have, or leave it out to accept any"
        ]
    );
    let Err(ContractError::Invalid(problems)) = scopes(r#"["api:", "api:"]"#) else {
        panic!("a repeated prefix was accepted");
    };
    assert_eq!(problems, ["`scopes.prefixes` lists `api:` more than once"]);
    for (prefixes, said) in [
        (
            r#"["unit: payments"]"#,
            "scope prefix `unit: payments` holds whitespace",
        ),
        (r#"[""]"#, "a scope prefix is empty"),
    ] {
        let Err(ContractError::Syntax(error)) = scopes(prefixes) else {
            panic!("{prefixes} was accepted");
        };
        assert!(error.to_string().contains(said), "{error}");
    }
}

#[test]
fn every_rule_across_fields_is_reported_at_once() {
    let text = format!(
        "{}{}",
        writable("~/.cargo/registry/"),
        "[[writable]]\npath = \"~/.cargo/registry\"\n[[writable]]\npath = \"/tmp/a\"\n[[writable]]\npath = \"/tmp/a\"\n"
    );
    let text = format!(
        "{text}[[checks]]\nname = \"lint\"\nrun = \"a\"\n[[checks]]\nname = \"lint\"\nrun = \"b\"\n\
         [[host_commands]]\nname = \"e2e\"\nrun = \"a\"\n[[host_commands]]\nname = \"e2e\"\nrun = \"b\"\n"
    );
    let Err(ContractError::Invalid(problems)) = RepoContract::parse(&text) else {
        panic!("duplicates were accepted");
    };
    assert_eq!(
        problems,
        [
            "`writable` lists `/tmp/a` more than once",
            "`writable` lists `~/.cargo/registry` more than once",
            "`checks` lists `lint` more than once",
            "`host_commands` lists `e2e` more than once",
        ]
    );
}

#[test]
fn the_schema_pins_the_version_and_refuses_unknown_keys() {
    let schema = serde_json::to_value(RepoContract::schema()).unwrap();
    assert_eq!(schema["title"], "steprail.toml");
    assert_eq!(schema["properties"]["version"]["const"], 0);
    assert_eq!(schema["additionalProperties"], false);
}

fn writable(path: &str) -> String {
    format!("version = 0\n[[writable]]\npath = {}\n", toml_string(path))
}

fn toml_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\"))
}
