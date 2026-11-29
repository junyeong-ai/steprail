//! The picture manifest a pictures command writes, and the schema such commands read.

use steprail_contract::{ManifestError, PictureManifest, RepoContract};

fn problems(text: &str) -> Vec<String> {
    match PictureManifest::parse(text) {
        Err(ManifestError::Invalid(problems)) => problems,
        other => panic!("expected rule violations, got {other:?}"),
    }
}

#[test]
fn a_manifest_lists_places_in_states() {
    let manifest = PictureManifest::parse(
        r#"{"pictures": [
            {"place": "settings/members", "state": "empty", "file": "members-empty.png"},
            {"place": "settings/members", "state": "with-error", "file": "shots/members-error.webp"}
        ]}"#,
    )
    .unwrap();
    assert_eq!(manifest.pictures.len(), 2);
    assert_eq!(manifest.pictures[1].file, "shots/members-error.webp");
}

#[test]
fn a_file_outside_the_evidence_directory_is_refused() {
    for file in [
        "/home/owner/.ssh/id_ed25519",
        "../outside.png",
        "shots/../../x.png",
        "",
    ] {
        let listed =
            format!(r#"{{"pictures": [{{"place": "a", "state": "b", "file": "{file}"}}]}}"#);
        assert_eq!(
            problems(&listed),
            [format!(
                "`{file}` is not a relative path inside the evidence directory"
            )]
        );
    }
}

#[test]
fn places_and_states_are_plain_labels_listed_once() {
    let found = problems(
        r#"{"pictures": [
            {"place": "home", "state": "empty", "file": "a.png"},
            {"place": "home", "state": "empty", "file": "b.png"},
            {"place": "home | x", "state": "", "file": "c.png"}
        ]}"#,
    );
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(
        found[0],
        "place `home` in state `empty` is listed more than once"
    );
    assert!(found[1].starts_with("`c.png` has the place \"home | x\""));
    assert!(found[2].starts_with("`c.png` has the state \"\""));
}

#[test]
fn an_unknown_key_is_refused_with_its_location() {
    let error = PictureManifest::parse(r#"{"pictures": [], "version": 1}"#).unwrap_err();
    assert!(matches!(error, ManifestError::Json(_)));
    assert!(
        error.to_string().contains("unknown field `version`"),
        "{error}"
    );
}

#[test]
fn the_contract_declares_a_pictures_command() {
    let contract = RepoContract::parse(
        "version = 0\n[evidence.pictures]\nrun = \"npm run pictures\"\ntimeout = \"5m\"\n",
    )
    .unwrap();
    let pictures = contract.evidence.pictures.unwrap();
    assert_eq!(pictures.run.as_ref(), "npm run pictures");
    assert!(
        RepoContract::parse("version = 0\n")
            .unwrap()
            .evidence
            .pictures
            .is_none()
    );
    assert!(RepoContract::parse("version = 0\n[evidence.screens]\nrun = \"x\"\n").is_err());
}
