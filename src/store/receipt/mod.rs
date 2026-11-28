//! Versioned, caller-approved evidence metadata on the existing portable Memory plane.
mod query;

use super::{
    MemoryEventInput, MemoryRelationInput, Store, hash_content, insert_memory_record,
    memory_fingerprint, memory_logical_bytes,
};
use crate::config::{self, MemorySetting};
use crate::error::{AppError, Result};
use chrono::{DateTime, SecondsFormat, Utc};
use clap::Subcommand;
use query::{Filter, Observation};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io::Read, path::Path};

pub(super) const EVENT_TYPE: &str = "lwc.receipt.v1";
const PREFIX: &str = "receipt:sha256:";
const MAX_INPUT: usize = 16384;

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Append or replay an approved metadata envelope. Use '-' for stdin.
    Record {
        #[arg(long)]
        json: String,
    },
    /// Resolve an exact immutable reference.
    Show { reference: String },
    /// Resolve a logical receipt to its unique current version.
    Current { id: String },
    /// Search exact metadata identifiers, preferring current versions.
    Search {
        #[command(flatten)]
        filter: Filter,
        #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
    /// Read last verification, superseded versions and outstanding checks.
    Brief {
        #[command(flatten)]
        filter: Filter,
        #[command(flatten)]
        observation: Observation,
        /// Emit compact JSON below 2,000 UTF-8 bytes including the line ending.
        #[arg(long)]
        short: bool,
    },
}

impl Command {
    pub(crate) fn is_write(&self) -> bool {
        matches!(self, Self::Record { .. })
    }

    pub(crate) fn run(self, scope: &str, database: &Path) -> Result<Value> {
        let settings = config::resolve_memory(scope, database)?;
        if settings.setting == MemorySetting::Disabled {
            return Err(AppError::new(
                "memory_disabled",
                "temporal memory is disabled for this scope",
            ));
        }
        if let Self::Record { json } = self {
            let raw = if json == "-" {
                let mut raw = String::new();
                std::io::stdin()
                    .take(MAX_INPUT as u64 + 1)
                    .read_to_string(&mut raw)?;
                raw
            } else {
                json
            };
            if raw.len() > MAX_INPUT {
                return Err(invalid("metadata exceeds 16 KiB"));
            }
            // Do not interpret @path, open evidence, or echo malformed/private input.
            let data: Metadata = serde_json::from_str(&raw)
                .map_err(|_| invalid("expected a v1 metadata object with known fields only"))?;
            let version = Version::new(data)?;
            return Store::open(scope, database)?.record_receipt(version, settings.max_bytes);
        }
        let store = Store::open_read_only(scope, database)?;
        match self {
            Self::Show { reference } => Ok(json!(store.resolve_receipt(&reference)?)),
            Self::Current { id } => {
                let versions = versions(&store.conn, &id)?;
                let heads = heads(&versions);
                match heads.as_slice() {
                    [one] => Ok(json!(one)),
                    [] => Err(missing()),
                    _ => Err(conflict(&heads)),
                }
            }
            Self::Search {
                filter,
                limit,
                offset,
            } => query::search(&store, &filter, limit as usize, offset),
            Self::Brief {
                filter,
                observation,
                short,
            } => query::brief(&store, &filter, &observation, short),
            Self::Record { .. } => unreachable!(),
        }
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Verified,
    Pending,
}

/// All strings are approved identifiers, paths or outcome codes. No body/snippet field.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Metadata {
    pub id: String,
    pub version: u32,
    pub task: String,
    pub owner: String,
    pub owner_file: String,
    pub repo: String,
    pub branch: String,
    pub sha: String,
    pub environment: String,
    pub entry: String,
    pub kind: String,
    pub at: String,
    pub state: State,
    pub result: String,
    pub evidence_id: String,
    pub evidence_sha256: String,
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default)]
    pub supersedes: Vec<String>,
    /// Exact multi-repository combination attested by this version, when supplied.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub combination: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_sha256: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Version {
    pub reference: String,
    #[serde(flatten)]
    pub metadata: Metadata,
}

fn invalid(message: &'static str) -> AppError {
    AppError::new("invalid_receipt", message)
}
fn missing() -> AppError {
    AppError::new(
        "receipt_not_found",
        "no such receipt version in the selected store",
    )
}
fn conflict(heads: &[&Version]) -> AppError {
    AppError::new(
        "receipt_head_conflict",
        "supply every current reference and the next version",
    )
    .with_details(json!({"heads": heads.iter().map(|h| &h.reference).collect::<Vec<_>>()}))
}
fn hex(value: &str, sizes: &[usize]) -> bool {
    sizes.contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn valid_ref(value: &str) -> bool {
    value.strip_prefix(PREFIX).is_some_and(|h| hex(h, &[64]))
}
fn identifier(value: &str) -> bool {
    !value.is_empty()
        && !value.contains("://")
        && value.len() <= 128
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.:/#@+".contains(c))
}

impl Version {
    fn new(mut m: Metadata) -> Result<Self> {
        if m.version == 0
            || m.keys.len() > 32
            || m.supersedes.len() > 64
            || ![
                &m.id,
                &m.task,
                &m.owner,
                &m.repo,
                &m.branch,
                &m.environment,
                &m.entry,
                &m.kind,
                &m.result,
                &m.evidence_id,
            ]
            .into_iter()
            .chain(&m.keys)
            .all(|v| identifier(v))
            || !identifier(&m.owner_file)
            || m.owner_file.starts_with('/')
            || m.owner_file.contains(':')
            || m.owner_file
                .split('/')
                .any(|c| matches!(c, "" | "." | ".."))
            || !hex(&m.sha, &[40, 64])
            || !hex(&m.evidence_sha256, &[64])
            || m.combination.len() > 64
            || m.combination
                .iter()
                .any(|(repo, sha)| !identifier(repo) || !hex(sha, &[40, 64]))
            || m.combination.get(&m.repo).is_some_and(|sha| sha != &m.sha)
            || m.artifact_sha256
                .as_deref()
                .is_some_and(|sha| !hex(sha, &[64]))
            || !m.supersedes.iter().all(|r| valid_ref(r))
        {
            return Err(invalid(
                "invalid identifier, relative owner file, version, digest or reference",
            ));
        }
        m.at = DateTime::parse_from_rfc3339(&m.at)
            .map_err(|_| invalid("at must be RFC3339"))?
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        m.keys.sort();
        m.keys.dedup();
        m.supersedes.sort();
        m.supersedes.dedup();
        let raw = encode(&m)?;
        if !crate::secret_scan::detect_possible_secret_reasons(Path::new("receipt.json"), &raw)
            .is_empty()
        {
            return Err(invalid("possible credential in metadata"));
        }
        let reference = format!("{PREFIX}{}", hash_content(&format!("{EVENT_TYPE}\0{raw}")));
        Ok(Self {
            reference,
            metadata: m,
        })
    }

    fn load(reference: String, context: String, raw: String) -> Result<Self> {
        let corrupt = || {
            AppError::new(
                "receipt_integrity",
                "stored receipt metadata does not match its immutable reference",
            )
        };
        let metadata = serde_json::from_str(&raw).map_err(|_| corrupt())?;
        let version = Self::new(metadata).map_err(|_| corrupt())?;
        if version.reference != reference || version.metadata.id != context {
            return Err(corrupt());
        }
        Ok(version)
    }
}

fn encode(data: &Metadata) -> Result<String> {
    serde_json::to_string(data).map_err(|_| invalid("cannot encode receipt metadata"))
}

const SELECT: &str = "SELECT e.id,e.context,f.value FROM memory_events e
    JOIN memory_fragments f ON f.event_id=e.id AND f.kind='observed' AND f.ordinal=0
    WHERE e.event_type=?1 AND e.id GLOB 'receipt:sha256:*'";
fn read_tuple(r: &rusqlite::Row<'_>) -> rusqlite::Result<(String, String, String)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
}
fn versions(conn: &Connection, id: &str) -> Result<Vec<Version>> {
    let mut stmt = conn.prepare(&format!("{SELECT} AND e.context=?2"))?;
    let rows = stmt.query_map(params![EVENT_TYPE, id], read_tuple)?;
    rows.map(|row| {
        let (r, c, m) = row?;
        Version::load(r, c, m)
    })
    .collect()
}

fn superseded(versions: &[Version]) -> BTreeSet<&str> {
    versions
        .iter()
        .flat_map(|v| v.metadata.supersedes.iter().map(String::as_str))
        .collect()
}
fn heads(versions: &[Version]) -> Vec<&Version> {
    let replaced = superseded(versions);
    versions
        .iter()
        .filter(|v| !replaced.contains(v.reference.as_str()))
        .collect()
}

impl Store {
    /// C1/C2 must resolve in the selected store, by the complete reference.
    pub(crate) fn resolve_receipt(&self, reference: &str) -> Result<Version> {
        if !valid_ref(reference) {
            return Err(invalid("expected receipt:sha256:<64 lowercase hex>"));
        }
        let (r, c, m) = self
            .conn
            .query_row(
                &format!("{SELECT} AND e.id=?2"),
                params![EVENT_TYPE, reference],
                read_tuple,
            )
            .optional()?
            .ok_or_else(missing)?;
        Version::load(r, c, m)
    }

    fn record_receipt(&mut self, version: Version, max_bytes: u64) -> Result<Value> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let m = &version.metadata;
        let prior = versions(&tx, &m.id)?;
        if prior.iter().any(|v| v.reference == version.reference) {
            return Ok(json!({"created":false,"receipt":version}));
        }
        let current = heads(&prior);
        let expected: BTreeSet<_> = current.iter().map(|v| &v.reference).collect();
        if m.supersedes.iter().collect::<BTreeSet<_>>() != expected
            || current
                .iter()
                .map(|v| v.metadata.version)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                != Some(m.version)
            || (!current.is_empty() && !current.iter().any(|v| v.metadata.task == m.task))
            || current.iter().any(|v| v.metadata.at > m.at)
        {
            return Err(conflict(&current));
        }
        let input = MemoryEventInput {
            request_id: None,
            event_type: EVENT_TYPE.into(),
            context: m.id.clone(),
            occurred_at: Some(m.at.clone()),
            valid_from: None,
            valid_to: None,
            pinned: true,
            observed: vec![encode(m)?],
            decision: vec![],
            constraints: vec![],
            learned: vec![],
            unresolved: vec![],
            outcome: vec![],
            changes: vec![],
            evidence: vec![],
            relations: m
                .supersedes
                .iter()
                .map(|r| MemoryRelationInput {
                    relation_type: "supersedes".into(),
                    target: r.clone(),
                    basis: None,
                })
                .collect(),
        };
        let logical_bytes = memory_logical_bytes(&input)?;
        let used: i64 = tx.query_row(
            "SELECT logical_bytes FROM memory_state WHERE id=1",
            [],
            |r| r.get(0),
        )?;
        if u64::try_from(used)
            .unwrap_or(u64::MAX)
            .saturating_add(logical_bytes as u64)
            > max_bytes
        {
            return Err(AppError::new(
                "receipt_capacity",
                "insufficient Memory capacity for a pinned receipt",
            ));
        }
        // Deterministic portable payload even when two offline replicas record the same evidence.
        insert_memory_record(
            &tx,
            &input,
            &version.reference,
            &m.at,
            &m.at,
            &memory_fingerprint(&input)?,
            logical_bytes,
        )?;
        tx.commit()?;
        Ok(json!({"created":true,"receipt":version}))
    }
}
