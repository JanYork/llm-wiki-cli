//! On-demand observations. A manifest describes the intended combination, never a deployment.
mod claims;
mod git;
mod gitea;
mod receipts;

use crate::error::{AppError, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    task: String,
    owner: String,
    repositories: BTreeMap<String, Repository>,
    environments: BTreeMap<String, Environment>,
    #[serde(default)]
    claims: Vec<claims::Claim>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Repository {
    checkout: PathBuf,
    gitea_repo: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Environment {
    /// Immutable expected commits for the environment. Attestations are resolved separately.
    combination: BTreeMap<String, String>,
    targets: Vec<Target>,
    #[serde(default)]
    receipts: Vec<receipts::Reference>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    repo: String,
    branch: String,
    source: Source,
    baseline: Option<Baseline>,
    /// Host-relative gitlink path -> member of this environment's combination.
    #[serde(default)]
    pins: BTreeMap<String, String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Baseline {
    sha: String,
    observed_at: DateTime<Utc>,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
enum Source {
    Git,
    Gitea,
}

enum Observation {
    Found(String),
    Missing,
    Unknown(&'static str),
}

impl Observation {
    fn sha(&self) -> Option<&str> {
        match self {
            Self::Found(s) => Some(s),
            _ => None,
        }
    }
    fn state(&self) -> &'static str {
        match self {
            Self::Found(_) => "observed",
            Self::Missing => "missing",
            Self::Unknown(_) => "unknown",
        }
    }
    fn reason(&self) -> Option<&'static str> {
        match self {
            Self::Unknown(reason) => Some(reason),
            _ => None,
        }
    }
}

fn invalid(message: &'static str) -> AppError {
    AppError::new("invalid_version_matrix", message)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    const MAX: u64 = 2 * 1024 * 1024;
    if !path.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn valid_slug_part(s: &str) -> bool {
    !matches!(s, "" | "." | "..")
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

impl Manifest {
    fn validate(&self) -> Result<()> {
        if self.task.trim().is_empty()
            || self.owner.trim().is_empty()
            || self.environments.is_empty()
        {
            return Err(invalid("task, owner and environments are required"));
        }
        for (id, repo) in &self.repositories {
            if id.is_empty()
                || repo.checkout.as_os_str().is_empty()
                || repo.gitea_repo.as_ref().is_some_and(|s| {
                    !s.split_once('/')
                        .is_some_and(|(a, b)| valid_slug_part(a) && valid_slug_part(b))
                })
            {
                return Err(invalid("invalid repository declaration"));
            }
        }
        for (name, env) in &self.environments {
            if name.is_empty()
                || env.targets.is_empty()
                || env
                    .combination
                    .iter()
                    .any(|(repo, sha)| !self.repositories.contains_key(repo) || !oid(sha))
            {
                return Err(invalid(
                    "environment requires targets and full commit IDs for its repositories",
                ));
            }
            let mut seen = BTreeSet::new();
            for t in &env.targets {
                if !env.combination.contains_key(&t.repo)
                    || !git::valid_branch(&t.branch)
                    || t.baseline.as_ref().is_some_and(|b| !oid(&b.sha))
                    || !seen.insert((&t.repo, &t.branch, t.source))
                {
                    return Err(invalid(
                        "invalid or duplicate target, branch, commit or baseline",
                    ));
                }
                if t.pins.iter().any(|(p, child)| {
                    !env.combination.contains_key(child)
                        || p.contains('\\')
                        || p.contains('\0')
                        || p.split('/').any(|part| matches!(part, "" | "." | ".."))
                }) {
                    return Err(invalid(
                        "pin requires a relative tree path and an expected repository",
                    ));
                }
            }
            if env.receipts.iter().any(|r| r.reference.trim().is_empty()) {
                return Err(invalid("empty receipt reference"));
            }
        }
        for c in &self.claims {
            c.validate()?;
        }
        Ok(())
    }
}

pub(crate) fn inspect(
    manifest_path: &Path,
    server: Option<&str>,
    authenticated: bool,
    index: Option<&Path>,
) -> Result<Value> {
    let manifest: Manifest =
        read_json(manifest_path).ok_or_else(|| invalid("cannot read matrix JSON (limit 2 MiB)"))?;
    manifest.validate()?;
    let base = manifest_path.parent().unwrap_or(Path::new("."));
    let gitea = server
        .map(|url| gitea::Gitea::new(url, authenticated))
        .transpose()?;
    let index = index.and_then(read_json::<receipts::PublicIndex>);
    let receipt_store = if manifest.environments.values().any(|env| {
        env.receipts
            .iter()
            .any(|r| r.reference.starts_with("receipt:sha256:"))
    }) {
        let cwd = std::env::current_dir()?;
        crate::scope::resolve_store_path(crate::scope::Scope::Project, &cwd)
            .ok()
            .and_then(|path| {
                let memory = crate::config::resolve_memory("project", &path.path).ok()?;
                if memory.setting == crate::config::MemorySetting::Disabled {
                    return None;
                }
                crate::store::Store::open_for_hook("project", path.path).ok()
            })
    } else {
        None
    };
    let mut environments = BTreeMap::new();
    for (name, env) in &manifest.environments {
        let mut targets = Vec::new();
        for t in &env.targets {
            let repo = &manifest.repositories[&t.repo];
            let path = base.join(&repo.checkout);
            let available = git::checkout(&path);
            let tip = match t.source {
                Source::Git if available => git::branch(&path, &t.branch),
                Source::Git => Observation::Unknown("checkout_unavailable"),
                Source::Gitea => match (&gitea, &repo.gitea_repo) {
                    (Some(client), Some(slug)) => client.branch(slug, &t.branch),
                    (None, _) => Observation::Unknown("gitea_not_authorized"),
                    _ => Observation::Unknown("gitea_repository_unspecified"),
                },
            };
            let expected = &env.combination[&t.repo];
            let (inclusion, inclusion_reason) = match &tip {
                Observation::Found(sha) if t.source == Source::Gitea && sha == expected => {
                    ("included", None)
                }
                Observation::Found(sha) if available => git::contains(&path, expected, sha),
                Observation::Missing => ("missing", None),
                Observation::Found(_) => ("unknown", Some("checkout_unavailable")),
                Observation::Unknown(reason) => ("unknown", Some(*reason)),
            };
            let mut pins = BTreeMap::new();
            for (link, child) in &t.pins {
                let expected_pin = &env.combination[child];
                let observed = match tip.sha() {
                    Some(sha) if available => git::pin(&path, sha, link),
                    _ => Observation::Unknown("host_tree_unavailable"),
                };
                let status = match &observed {
                    Observation::Found(sha) if sha == expected_pin => "matched",
                    Observation::Found(_) => "mismatch",
                    _ => observed.state(),
                };
                pins.insert(link, json!({"repo":child,"expected":expected_pin,"actual":observed.sha(),"status":status,"reason":observed.reason()}));
            }
            let baseline_state = match (&t.baseline, tip.sha()) {
                (None, _) => "unrecorded",
                (Some(_), None) => "unknown",
                (Some(b), Some(sha)) if b.sha == sha => "unchanged",
                _ => "changed",
            };
            targets.push(json!({
                "repo":t.repo,"branch":t.branch,"source":t.source,"observed_at":Utc::now(),
                "checkout":repo.checkout,"gitea_repo":repo.gitea_repo,
                "expected":expected,"tip":tip.sha(),"branch_status":tip.state(),"reason":tip.reason(),
                "inclusion":inclusion,"inclusion_reason":inclusion_reason,"baseline":t.baseline,"baseline_status":baseline_state,"pins":pins,
            }));
        }
        let receipts: Vec<_> = env
            .receipts
            .iter()
            .map(|r| {
                receipts::resolve(
                    r,
                    receipt_store.as_ref(),
                    index.as_ref(),
                    &manifest.task,
                    name,
                    &env.combination,
                )
            })
            .collect();
        environments.insert(
            name,
            json!({"combination":env.combination,"targets":targets,"receipts":receipts}),
        );
    }
    let now = Utc::now();
    Ok(
        json!({"task":manifest.task,"owner":manifest.owner,"observed_at":now,"environments":environments,
        "worktrees":claims::inspect(base, &manifest.claims, now)}),
    )
}
