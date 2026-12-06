use std::collections::BTreeSet;
use std::path::{Component, Path};

use schemars::JsonSchema;
use serde::Deserialize;

/// What a pictures command took, written as `pictures.json` beside the images.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "pictures.json")]
pub struct PictureManifest {
    /// One entry per image, at most 100.
    #[schemars(length(max = 100))]
    pub pictures: Vec<Picture>,
}

/// One image of one place in one state.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    /// Which place in the product, as the repository names it, such as `settings/members`: letters,
    /// digits, and `-`, `_`, `.` or `/` between them.
    #[schemars(regex(pattern = r"^[A-Za-z0-9]+([-_./][A-Za-z0-9]+)*$"))]
    pub place: String,
    /// Which state of that place, such as `empty` or `with-error`, named as a place is.
    #[schemars(regex(pattern = r"^[A-Za-z0-9]+([-_./][A-Za-z0-9]+)*$"))]
    pub state: String,
    /// The image, a PNG, JPEG or WebP file, as a relative path inside the evidence directory.
    pub file: String,
}

/// Why a `pictures.json` cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// Not valid JSON, or not this shape. The message carries the location.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// The entries break the manifest's rules. Every problem is listed.
    #[error("{}", .0.join("\n"))]
    Invalid(Vec<String>),
}

impl PictureManifest {
    /// The manifest's file name in the evidence directory.
    pub const FILE: &str = "pictures.json";

    /// The environment variable that names the evidence directory to a pictures command.
    pub const DIR_VARIABLE: &str = "STEPRAIL_EVIDENCE_DIR";

    /// The format version, which names the rendered schema.
    pub const VERSION: i64 = 0;

    /// The most pictures one manifest lists.
    pub const MAX_PICTURES: usize = 100;

    /// Parses and checks a manifest. Whether each file exists and is an image is for the caller,
    /// which knows the directory.
    ///
    /// # Errors
    ///
    /// Returns the JSON error with its location, or every rule the entries break.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let manifest: Self = serde_json::from_str(text)?;
        let mut problems = Vec::new();
        if manifest.pictures.len() > Self::MAX_PICTURES {
            problems.push(format!(
                "it lists {} pictures; at most {} are taken",
                manifest.pictures.len(),
                Self::MAX_PICTURES
            ));
        }
        let mut seen = BTreeSet::new();
        for picture in &manifest.pictures {
            for (field, value) in [("place", &picture.place), ("state", &picture.state)] {
                if !is_label(value) {
                    problems.push(format!(
                        "`{}` has the {field} {value:?}, which is not letters and digits joined by `-`, `_`, `.` or `/`",
                        picture.file
                    ));
                }
            }
            if !seen.insert((picture.place.as_str(), picture.state.as_str())) {
                problems.push(format!(
                    "place `{}` in state `{}` is listed more than once",
                    picture.place, picture.state
                ));
            }
            if !is_inside(&picture.file) {
                problems.push(format!(
                    "`{}` is not a relative path inside the evidence directory",
                    picture.file
                ));
            }
        }
        if problems.is_empty() {
            Ok(manifest)
        } else {
            Err(ManifestError::Invalid(problems))
        }
    }

    /// The JSON Schema of `pictures.json`, for the pictures commands that write it.
    #[must_use]
    pub fn schema() -> schemars::Schema {
        schemars::schema_for!(Self)
    }

    /// The file name its schema is published under, in `contracts/` and among the step tools'
    /// resources.
    #[must_use]
    pub fn schema_file() -> String {
        format!("steprail-pictures.v{}.schema.json", Self::VERSION)
    }
}

fn is_label(value: &str) -> bool {
    !value.is_empty()
        && value
            .split(['-', '_', '.', '/'])
            .all(|word| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_alphanumeric()))
}

fn is_inside(file: &str) -> bool {
    let path = Path::new(file);
    path.components().next().is_some()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}
