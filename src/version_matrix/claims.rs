use super::invalid;
use crate::error::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Claim {
    checkout: PathBuf,
    task: String,
    owner: String,
    claimed_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    released_at: Option<DateTime<Utc>>,
    recovery: Recovery,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Recovery {
    Normal,
    Interrupted,
    Resumed,
    Unknown,
}

impl Claim {
    pub(super) fn validate(&self) -> Result<()> {
        if self.task.trim().is_empty()
            || self.owner.trim().is_empty()
            || self.checkout.as_os_str().is_empty()
            || self.expires_at <= self.claimed_at
            || self.released_at.is_some_and(|t| t < self.claimed_at)
        {
            return Err(invalid(
                "invalid claim owner, task, checkout or occupancy interval",
            ));
        }
        Ok(())
    }

    fn state(&self, now: DateTime<Utc>) -> &'static str {
        if self.claimed_at > now {
            "scheduled"
        } else if self.released_at.is_some_and(|t| t <= now) {
            "released"
        } else if self.expires_at <= now {
            "expired"
        } else {
            "active"
        }
    }
}

pub(super) fn inspect(base: &Path, claims: &[Claim], now: DateTime<Utc>) -> Vec<Value> {
    let mut trees = BTreeMap::<PathBuf, Vec<&Claim>>::new();
    for c in claims {
        let declared = base.join(&c.checkout);
        let key = declared.canonicalize().unwrap_or(declared);
        trees.entry(key).or_default().push(c);
    }
    trees
        .into_iter()
        .map(|(tree, declarations)| {
            let mut owners = BTreeSet::new();
            let claims: Vec<_> = declarations
                .iter()
                .map(|c| {
                    let state = c.state(now);
                    if state == "active" {
                        owners.insert(&c.owner);
                    }
                    json!({"declaration":c, "state":state})
                })
                .collect();
            let checkout_status = if super::git::checkout(&tree) {
                "observed"
            } else {
                "unknown"
            };
            json!({"checkout":tree,"checkout_status":checkout_status,"conflict":owners.len()>1,
            "active_owners":owners,"claims":claims})
        })
        .collect()
}
