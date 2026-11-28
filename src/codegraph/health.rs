use super::*;
use rusqlite::OptionalExtension;

const BUILD_RECEIPT: &str = "lwc-full-build.json";

// The pinned daemon records state transitions here. Report the latest
// observed transition, without implying the process is still alive.
fn last_watcher_event(index: &Path) -> Option<&'static str> {
    use std::io::{Seek, SeekFrom};
    let path = index.join("daemon.log");
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(metadata.len().saturating_sub(16384)))
        .ok()?;
    let mut bytes = Vec::new();
    file.take(16384).read_to_end(&mut bytes).ok()?;
    String::from_utf8_lossy(&bytes)
        .lines()
        .rev()
        .find_map(|line| {
            let (_, message) = line.split_once("[CodeGraph MCP] ")?;
            if message.starts_with("File watcher degraded") {
                Some("degraded")
            } else if message.contains("watcher retrying automatically")
                || message.starts_with("Writer lock retry interval capped")
            {
                Some("waiting_for_writer")
            } else if message.starts_with("File watcher active")
                || message.starts_with("Watcher recovered after writer lock")
            {
                Some("active")
            } else {
                None
            }
        })
}

#[derive(Serialize, Deserialize)]
struct FullBuild {
    checkout: PathBuf,
    completed_at: chrono::DateTime<chrono::Utc>,
    commit: Option<String>,
}

fn clean_head(project: &Path) -> Option<String> {
    let (root, head) = source_identity(project);
    if root? != project.canonicalize().ok()? {
        return None;
    }
    let status = Command::new("git")
        .current_dir(project)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .args(["status", "--porcelain", "--untracked-files=normal"])
        .output()
        .ok()?;
    status.status.success().then_some(())?;
    status.stdout.is_empty().then_some(head).flatten()
}

fn complete_time(paths: &Paths) -> Option<chrono::DateTime<chrono::Utc>> {
    validate_index(paths).ok()?;
    let db =
        crate::store::open_snapshot_connection(&paths.index.join("codegraph.db"), Duration::ZERO)
            .ok()?;
    let time = db
        .query_row(
            "SELECT updated_at FROM project_metadata WHERE key='index_state' AND value='complete'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .ok()?;
    chrono::DateTime::from_timestamp_millis(time)
}

pub(super) fn full_build(paths: &Paths, args: &[OsString]) -> Result<Value> {
    if paths.external.is_some() {
        return execute(paths, args);
    }
    let previous = complete_time(paths);
    let before = clean_head(&paths.project);
    let result = execute(paths, args)?;
    if let Some(completed_at) = complete_time(paths).filter(|t| Some(*t) != previous) {
        let receipt = FullBuild {
            checkout: paths.project.clone(),
            completed_at,
            commit: before.filter(|sha| clean_head(&paths.project).as_ref() == Some(sha)),
        };
        let mut file = tempfile::NamedTempFile::new_in(&paths.index)?;
        serde_json::to_writer(file.as_file_mut(), &receipt).map_err(io::Error::other)?;
        file.persist(paths.index.join(BUILD_RECEIPT))
            .map_err(|e| e.error)?;
    }
    Ok(result)
}

// Find the source worktree before looking at the Wiki-selected index root.
// Keep Git off the common non-repository Hook path, and bound a slow Git
// invocation independently from the SQLite observation.
fn source_identity(source: &Path) -> (Option<PathBuf>, Option<String>) {
    let Some(root) = source.ancestors().find(|p| p.join(".git").exists()) else {
        return (None, None);
    };
    let probe = (|| -> Option<(PathBuf, Option<String>)> {
        let mut child = Command::new("git")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .current_dir(source)
            .args(["rev-parse", "--show-toplevel", "--verify", "HEAD"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + Duration::from_millis(150);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        };
        let mut output = String::new();
        child
            .stdout
            .take()?
            .take(8192)
            .read_to_string(&mut output)
            .ok()?;
        let output = output.trim_end_matches(['\r', '\n']);
        let (path, sha) = if status.success() {
            let (path, sha) = output.rsplit_once('\n')?;
            (path.trim_end_matches('\r'), Some(sha))
        } else {
            (output, None)
        };
        let path = Path::new(path);
        Some((path.canonicalize().ok()?, sha.map(str::to_owned)))
    })();
    match probe {
        Some((path, sha)) => (Some(path), sha),
        // The marker still identifies a potential nested worktree. An unknown
        // HEAD keeps strict mode closed when Git cannot verify the checkout.
        None => (
            Some(root.canonicalize().unwrap_or_else(|_| root.to_path_buf())),
            None,
        ),
    }
}

pub(super) fn observe(paths: &Paths, source: &Path) -> Value {
    let (git_root, head) = source_identity(source);
    let mismatch = git_root.as_ref().is_some_and(|root| {
        !paths
            .project
            .canonicalize()
            .is_ok_and(|checkout| checkout.starts_with(root))
    });
    let mut reasons = Vec::new();
    if mismatch {
        reasons.push("source_checkout_mismatch");
    }
    if git_root.is_some() && head.is_none() {
        reasons.push("source_head_unknown");
    }

    let mut marker = None;
    let mut successful_refresh = None;
    let mut recorded_build = None;
    let mut watcher = None;
    let mut pending = None;
    let mut unmatched = None;
    let observation = (|| -> Result<()> {
        validate_index(paths)?;
        if paths.external.is_none() {
            watcher = last_watcher_event(&paths.index);
            match watcher {
                Some("degraded") => reasons.push("watcher_degraded"),
                Some("waiting_for_writer") => reasons.push("watcher_waiting_for_writer"),
                _ => (),
            }
        }
        let receipt = paths.index.join(BUILD_RECEIPT);
        if paths.external.is_none()
            && fs::symlink_metadata(&receipt).is_ok_and(|m| m.is_file() && m.len() <= 8192)
        {
            recorded_build = fs::File::open(receipt)
                .ok()
                .and_then(|f| serde_json::from_reader::<_, FullBuild>(f.take(8192)).ok())
                .filter(|r| r.checkout == paths.project);
        }
        if paths.external.is_none()
            && fs::symlink_metadata(paths.index.join("codegraph.lock")).is_ok()
        {
            reasons.push("writer_lock_present");
        }
        let database = paths.index.join("codegraph.db");
        let conn = crate::store::open_snapshot_connection(&database, Duration::ZERO)?;
        // Older and independent schemas can lack indexes. Bound SQLite work
        // even when this receipt is requested on the Hook path.
        let deadline = Instant::now() + Duration::from_millis(50);
        conn.progress_handler(1000, Some(move || Instant::now() >= deadline))?;
        let tx = conn.unchecked_transaction()?;
        let counts = tx.query_row(
            "SELECT (SELECT count(*) FROM unresolved_refs WHERE status='pending'),
                    EXISTS(SELECT 1 FROM unresolved_refs WHERE status='failed')",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)),
        )?;
        pending = Some(counts.0);
        unmatched = Some(counts.1);
        if let Some((state, updated_at)) = tx
            .query_row(
                "SELECT value, updated_at FROM project_metadata WHERE key='index_state' AND value IN ('indexing','partial','failed','complete')",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?
        {
            if state == "complete" {
                successful_refresh = chrono::DateTime::from_timestamp_millis(updated_at);
            }
            marker = Some(state);
        }
        Ok(())
    })();
    if let Err(e) = observation {
        reasons.push(match e.code {
            "codegraph_index_missing" | "codegraph_index_invalid" => e.code,
            _ => "index_evidence_unavailable",
        });
    }
    match marker.as_deref() {
        Some("complete") => (),
        Some("partial" | "indexing" | "failed") => reasons.push("index_build_incomplete"),
        _ => reasons.push("index_state_unknown"),
    }
    if pending.is_some_and(|n| n > 0) {
        reasons.push("pending_references");
    }
    if unmatched == Some(true) {
        reasons.push("unmatched_references");
    }
    let relationship = if reasons.is_empty() {
        "complete"
    } else if mismatch
        || matches!(watcher, Some("degraded" | "waiting_for_writer"))
        || reasons.contains(&"writer_lock_present")
        || pending.is_some_and(|n| n > 0)
        || unmatched == Some(true)
        || matches!(marker.as_deref(), Some("indexing" | "partial" | "failed"))
    {
        "incomplete"
    } else {
        "unknown"
    };

    let indexed_commit = recorded_build
        .as_ref()
        .filter(|r| Some(r.completed_at) == successful_refresh)
        .and_then(|r| r.commit.as_ref());
    let last_successful_refresh =
        successful_refresh.or_else(|| recorded_build.as_ref().map(|r| r.completed_at));
    json!({
        "state": match relationship { "complete" => "ready", "incomplete" => "degraded", _ => "unknown" },
        "git_root": git_root, "source_head": head, "index_checkout": paths.project, "index_root": paths.index,
        "indexed_commit": indexed_commit, "indexed_commit_scope":"last_complete_full_build",
        "last_observed_full_build":recorded_build, "index_state": marker,
        "last_observed_watcher_event":watcher,
        "relationship_scope": "native_index_only", "relationship_completeness": relationship,
        "pending_references": pending, "has_unmatched_references": unmatched,
        "last_successful_refresh": last_successful_refresh, "refresh_scope": "last_recorded_complete_full_index",
        "file_hash_coverage": {"scope":"explicit_files_only","checked":0,"fresh":0},
        "degradation_reasons": reasons,
    })
}

pub(super) fn add_file_coverage(health: &mut Value, checks: &[Value]) {
    health["file_hash_coverage"] = json!({
        "scope":"explicit_files_only","checked":checks.len(),
        "fresh":checks.iter().filter(|c| c["state"] == "fresh").count(),
    });
}

pub(crate) fn require_complete(health: &Value) -> Result<()> {
    if health["relationship_completeness"] != "complete" {
        return Err(AppError::new(
            "codegraph_completeness_unproven",
            "the selected index cannot establish complete recorded relationships",
        )
        .with_details(health.clone()));
    }
    Ok(())
}
