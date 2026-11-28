use super::{EVENT_TYPE, Metadata, State, Store, Version, hex, identifier, invalid, read_tuple};
use crate::error::Result;
use chrono::NaiveDate;
use clap::Args;
use rusqlite::{Connection, params_from_iter};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Args, Default)]
pub(crate) struct Filter {
    /// Exact task, stream, repo, entry, evidence ID or indexed key (Issue/PR/symbol).
    query: Option<String>,
    #[arg(long)]
    id: Option<String>,
    #[arg(long)]
    task: Option<String>,
    #[arg(long)]
    owner: Option<String>,
    #[arg(long)]
    owner_file: Option<String>,
    #[arg(long)]
    repo: Option<String>,
    #[arg(long)]
    branch: Option<String>,
    #[arg(long)]
    sha: Option<String>,
    #[arg(long, alias = "env")]
    environment: Option<String>,
    #[arg(long)]
    entry: Option<String>,
    #[arg(long, alias = "type")]
    kind: Option<String>,
    /// Inclusive UTC calendar date (YYYY-MM-DD).
    #[arg(long, conflicts_with_all=["since","until"])]
    date: Option<NaiveDate>,
    #[arg(long)]
    since: Option<NaiveDate>,
    #[arg(long)]
    until: Option<NaiveDate>,
}

#[derive(Args)]
pub(crate) struct Observation {
    /// Current branch tip reported by the Git/CI adapter for --repo and --branch.
    #[arg(long, requires_all=["repo","branch"], conflicts_with_all=["source_failed", "git_remote"])]
    observed_sha: Option<String>,
    /// The requested source check failed. Preserve the last recorded verification.
    #[arg(long, requires_all=["repo","branch"])]
    source_failed: bool,
    /// Query this named Git remote in the current checkout (for example origin).
    #[arg(long, requires_all=["repo","branch"], conflicts_with="source_failed")]
    git_remote: Option<String>,
}

#[derive(Serialize)]
struct Hit {
    #[serde(flatten)]
    version: Version,
    superseded: bool,
    conflicting_heads: bool,
}
impl Hit {
    fn m(&self) -> &Metadata {
        &self.version.metadata
    }
}

// Determine current heads over the whole stream before applying environment or date filters.
// The type/context index bounds this to receipt events, independent of ordinary Wiki/Memory size.
fn select(conn: &Connection, f: &Filter, page: Option<(usize, usize)>) -> Result<Vec<Hit>> {
    if f.since.zip(f.until).is_some_and(|(a, b)| a > b) {
        return Err(invalid("since must be on or before until"));
    }
    let mut args = vec![EVENT_TYPE.to_string()];
    let mut sql = String::from("WITH revisions AS (
        SELECT e.id AS ref,e.context,f.value AS metadata,
               NOT EXISTS(SELECT 1 FROM memory_relations r JOIN memory_events child ON child.id=r.event_id
                   WHERE r.target_event_id=e.id AND r.relation_type='supersedes'
                   AND child.event_type=e.event_type AND child.context=e.context) AS head
        FROM memory_events e JOIN memory_fragments f ON f.event_id=e.id AND f.kind='observed' AND f.ordinal=0
        WHERE e.event_type=? AND e.id GLOB 'receipt:sha256:*'");
    if let Some(id) = &f.id {
        sql.push_str(" AND e.context=?");
        args.push(id.clone());
    }
    sql.push_str(
        "), classified AS (
        SELECT *, SUM(head) OVER(PARTITION BY context) AS heads FROM revisions
        ) SELECT ref,context,metadata,head,heads FROM classified WHERE 1=1",
    );
    for (key, value) in [
        ("task", &f.task),
        ("owner", &f.owner),
        ("owner_file", &f.owner_file),
        ("repo", &f.repo),
        ("branch", &f.branch),
        ("sha", &f.sha),
        ("environment", &f.environment),
        ("entry", &f.entry),
        ("kind", &f.kind),
    ] {
        if let Some(value) = value {
            sql.push_str(&format!(" AND json_extract(metadata,'$.{key}')=?"));
            args.push(value.clone());
        }
    }
    if let Some(query) = &f.query {
        sql.push_str(" AND (? IN (context,metadata->>'task',metadata->>'repo',metadata->>'entry',metadata->>'evidence_id')
                           OR EXISTS(SELECT 1 FROM json_each(metadata,'$.keys') WHERE value=?))");
        args.extend([query.clone(), query.clone()]);
    }
    for (op, date) in [(">=", f.date.or(f.since)), ("<=", f.date.or(f.until))] {
        if let Some(date) = date {
            sql.push_str(&format!(" AND substr(metadata->>'at',1,10){op}?"));
            args.push(date.to_string());
        }
    }
    sql.push_str(
        " ORDER BY head DESC,metadata->>'at' DESC,CAST(metadata->>'version' AS INTEGER) DESC,ref",
    );
    if let Some((limit, offset)) = page {
        sql.push_str(" LIMIT ? OFFSET ?");
        args.push(limit.to_string());
        args.push(
            i64::try_from(offset)
                .map_err(|_| invalid("offset too large"))?
                .to_string(),
        );
    }
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), |r| {
        Ok((read_tuple(r)?, r.get::<_, bool>(3)?, r.get::<_, i64>(4)?))
    })?;
    rows.map(|row| {
        let ((reference, context, raw), head, heads) = row?;
        Ok(Hit {
            version: Version::load(reference, context, raw)?,
            superseded: !head,
            conflicting_heads: head && heads > 1,
        })
    })
    .collect()
}

pub(super) fn search(store: &Store, f: &Filter, limit: usize, offset: usize) -> Result<Value> {
    let start = Instant::now();
    let hits = select(&store.conn, f, Some((limit, offset)))?;
    Ok(json!({"results":hits,"offset":offset,"elapsed_us":start.elapsed().as_micros() as u64}))
}

impl Observation {
    fn source(&self, f: &Filter) -> Result<Value> {
        if self.observed_sha.is_none() && !self.source_failed && self.git_remote.is_none() {
            return Ok(json!({"status":"offline"}));
        }
        let (Some(repo), Some(branch)) = (&f.repo, &f.branch) else {
            return Err(invalid("a branch observation requires repo and branch"));
        };
        if !identifier(repo) || !identifier(branch) {
            return Err(invalid("invalid observation scope"));
        }
        let mut source = json!({"repo":repo,"branch":branch,"status":"failed"});
        if let Some(remote) = &self.git_remote {
            if remote.is_empty()
                || remote.len() > 64
                || remote.starts_with('-')
                || !remote
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            {
                return Err(invalid("expected a Git remote name"));
            }
            source["remote"] = json!(remote);
            if let Some(sha) = remote_tip(remote, branch) {
                source["status"] = json!("live");
                source["sha"] = json!(sha);
            }
            source["checked_at"] =
                json!(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        } else if let Some(sha) = &self.observed_sha {
            if !hex(sha, &[40, 64]) {
                return Err(invalid(
                    "observed SHA must be a full lowercase Git object ID",
                ));
            }
            source["status"] = json!("reported");
            source["sha"] = json!(sha);
        }
        Ok(source)
    }
}

fn remote_tip(remote: &str, branch: &str) -> Option<String> {
    use std::{
        io::Read,
        process::{Command, Stdio},
        time::Duration,
    };
    let reference = format!("refs/heads/{branch}");
    let mut child = Command::new("git")
        .args([
            "ls-remote",
            "--exit-code",
            "--refs",
            "--",
            remote,
            &reference,
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if !crate::sync::wait_child(
        &mut child,
        Duration::from_secs(5),
        "Git observation timed out",
    )
    .ok()?
    .success()
    {
        return None;
    }
    let mut response = String::new();
    child
        .stdout
        .take()?
        .take(512)
        .read_to_string(&mut response)
        .ok()?;
    let (sha, name) = response.trim_end().split_once('\t')?;
    (name == reference && hex(sha, &[40, 64])).then(|| sha.to_string())
}

fn recheck_reason(hit: &Hit, source: &Value) -> Option<&'static str> {
    if hit.superseded {
        return None;
    }
    if hit.conflicting_heads {
        return Some("conflicting_heads");
    }
    if source["sha"].as_str().is_some_and(|sha| sha != hit.m().sha) {
        return Some("baseline_moved");
    }
    if hit.m().state == State::Pending {
        return Some("pending");
    }
    if source["status"] == "failed" {
        return Some("source_failed");
    }
    None
}

fn summary(hit: &Hit, short: bool) -> Value {
    if !short {
        return json!(hit);
    }
    let m = hit.m();
    json!({"reference":hit.version.reference,"owner":m.owner,"version":m.version,"at":m.at,"result":m.result,"state":m.state,"superseded":hit.superseded})
}

pub(super) fn brief(
    store: &Store,
    f: &Filter,
    observation: &Observation,
    short: bool,
) -> Result<Value> {
    let source = observation.source(f)?;
    let hits = select(&store.conn, f, None)?;
    let last = hits
        .iter()
        .filter(|h| h.m().state == State::Verified)
        .max_by_key(|h| (&h.m().at, h.m().version, &h.version.reference));
    let superseded: Vec<_> = hits.iter().filter(|h| h.superseded).collect();
    let pending: Vec<_> = hits
        .iter()
        .filter_map(|hit| recheck_reason(hit, &source).map(|reason| (hit, reason)))
        .collect();
    let mut brief = json!({"source":source,"last_verified":last.map(|h|summary(h,short)),
        "last_verified_at":last.map(|h|&h.m().at),"superseded":[],"pending":[],
        "superseded_count":superseded.len(),"pending_count":pending.len()});
    // Reserve one sample in each category before filling the remaining byte budget.
    // Whole compact JSON records only: references and multibyte identifiers never get split.
    for i in 0..superseded.len().max(pending.len()) {
        let mut added = false;
        for (key, row) in [
            (
                "pending",
                pending.get(i).map(|(h, reason)| {
                    let mut v = summary(h, short);
                    v["reason"] = json!(reason);
                    v
                }),
            ),
            ("superseded", superseded.get(i).map(|h| summary(h, short))),
        ] {
            if let Some(row) = row {
                brief[key].as_array_mut().unwrap().push(row);
                if short && brief.to_string().len() + 1 >= 2000 {
                    brief[key].as_array_mut().unwrap().pop();
                } else {
                    added = true;
                }
            }
        }
        if short && !added {
            break;
        }
    }
    if short {
        println!("{brief}");
        return Ok(Value::Null);
    }
    Ok(brief)
}
