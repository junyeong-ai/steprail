//! The JSON Schemas of the public contracts, one per contract and major version: the files
//! `contracts/` holds for tools built apart from Steprail, and the resources the step tools serve
//! to the agent that writes a repository's contract, its pictures, roadmap or branches command, or a
//! tool that reads what a publish did.

use crate::{
    BranchFacts, PictureManifest, PublishReport, RepoContract, RoadmapItems, StepTrailers,
    WorkReport,
};

/// A public contract's JSON Schema, with the file name it is published under.
pub struct ContractSchema {
    /// The file name, such as `steprail-toml.v0.schema.json`.
    pub file: String,
    /// The schema.
    pub schema: schemars::Schema,
}

impl ContractSchema {
    /// The schema as its file holds it: pretty-printed JSON with its keys sorted, ending in a
    /// newline.
    ///
    /// # Errors
    ///
    /// Returns the error when the schema cannot be written as JSON.
    pub fn text(&self) -> Result<String, serde_json::Error> {
        serde_json::to_value(&self.schema)
            .and_then(|value| serde_json::to_string_pretty(&value))
            .map(|text| text + "\n")
    }
}

/// Every public contract's schema.
#[must_use]
pub fn schemas() -> Vec<ContractSchema> {
    vec![
        ContractSchema {
            file: RepoContract::schema_file(),
            schema: RepoContract::schema(),
        },
        ContractSchema {
            file: StepTrailers::schema_file(),
            schema: StepTrailers::schema(),
        },
        ContractSchema {
            file: PictureManifest::schema_file(),
            schema: PictureManifest::schema(),
        },
        ContractSchema {
            file: RoadmapItems::schema_file(),
            schema: RoadmapItems::schema(),
        },
        ContractSchema {
            file: BranchFacts::schema_file(),
            schema: BranchFacts::schema(),
        },
        ContractSchema {
            file: PublishReport::schema_file(),
            schema: PublishReport::schema(),
        },
        ContractSchema {
            file: WorkReport::schema_file(),
            schema: WorkReport::schema(),
        },
    ]
}
