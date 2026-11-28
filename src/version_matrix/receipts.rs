//! Input is a caller-authorized projection of B1 public metadata.
//! References are opaque keys. Never open a reference as a path or URL.
use super::oid;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Reference {
    pub(super) reference: String,
    kind: Kind,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    VerifiedCombination,
    ReleaseArtifact,
    BusinessTest,
}

pub(super) type PublicIndex = BTreeMap<String, Value>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    task: String,
    environment: String,
    kind: Kind,
    observed_at: DateTime<Utc>,
    outcome: Outcome,
    /// The commits attested by this receipt, independently of current branch tips.
    #[serde(default)]
    combination: BTreeMap<String, String>,
    /// Optional authorized content digest, never an artifact path or download URL.
    artifact_sha256: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Passed,
    Failed,
    Published,
    Pending,
}

pub(super) fn resolve(
    r: &Reference,
    index: Option<&PublicIndex>,
    task: &str,
    environment: &str,
    expected: &BTreeMap<String, String>,
) -> Value {
    let mut result = json!({"reference": r.reference, "kind":r.kind, "source":"receipt",
        "checked_at":Utc::now(), "status":"unknown"});
    let Some(m) = index
        .and_then(|i| i.get(&r.reference))
        .and_then(|record| Metadata::deserialize(record).ok())
    else {
        return result;
    };
    if m.task != task
        || m.environment != environment
        || m.kind != r.kind
        || (matches!(m.outcome, Outcome::Published) && m.kind != Kind::ReleaseArtifact)
        || m.combination.values().any(|v| !oid(v))
        || m.artifact_sha256
            .as_ref()
            .is_some_and(|v| v.len() != 64 || !oid(v))
    {
        return result;
    }
    result["status"] = json!("observed");
    result["observed_at"] = json!(m.observed_at);
    result["outcome"] = json!(m.outcome);
    result["artifact_sha256"] = json!(m.artifact_sha256);
    result["combination"] = json!(m.combination);
    result["combination_status"] = json!(if m.combination.is_empty() {
        "unknown"
    } else if &m.combination == expected {
        "matched"
    } else {
        "different"
    });
    result
}
