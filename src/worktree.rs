//! Explicit, invocation-local reads across registered worktrees on this host.
use crate::{
    error::{AppError, Result},
    scope::{Scope, configured_project_paths, explicit_project_store, init_store_path},
    store::{Store, memory_event_coverage},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) struct Family {
    source: PathBuf,
    target: PathBuf,
    common_dir: PathBuf,
}

fn git(cwd: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    for key in [
        "GIT_DIR",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
    ] {
        cmd.env_remove(key);
    }
    let output = cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(AppError::new(
            "worktree_unverified",
            format!("cannot verify Git worktree at {}", cwd.display()),
        ));
    }
    Ok(output.stdout)
}

fn git_path(bytes: &[u8]) -> Result<&Path> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(Path::new(std::ffi::OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(bytes)
            .map(Path::new)
            .map_err(|_| AppError::new("worktree_unverified", "invalid Git path encoding"))
    }
}

fn local_absolute(path: &Path) -> Result<()> {
    #[cfg(windows)]
    let local = matches!(path.components().next(), Some(std::path::Component::Prefix(p))
        if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)));
    #[cfg(not(windows))]
    let local = !path.as_os_str().as_encoded_bytes().starts_with(b"//");
    if local && path.is_absolute() {
        return Ok(());
    }
    Err(AppError::new(
        "worktree_path_invalid",
        "an absolute local checkout path is required",
    ))
}

fn rev_path(cwd: &Path, field: &str) -> Result<PathBuf> {
    let out = git(cwd, &["rev-parse", "--path-format=absolute", field])?;
    let path = git_path(out.strip_suffix(b"\n").unwrap_or(&out))?;
    local_absolute(path)?;
    Ok(path.to_owned())
}

impl Family {
    pub(crate) fn verify(cwd: &Path, requested: &Path) -> Result<Self> {
        let configured = configured_project_paths(cwd)?;
        Self::within(
            cwd,
            requested,
            configured.as_ref().map(|(_, root)| root.as_path()),
        )
    }

    pub(crate) fn within(cwd: &Path, requested: &Path, boundary: Option<&Path>) -> Result<Self> {
        local_absolute(requested)?;
        let target = fs::canonicalize(requested)?;
        local_absolute(&target)?;
        if let Some(root) = boundary {
            crate::scope::ensure_project_path(&target, root)?;
        }
        let source_top = rev_path(cwd, "--show-toplevel")?;
        let source = fs::canonicalize(&source_top)?;
        let current = fs::canonicalize(cwd)?;
        if crate::scope::git_boundary(&current, boundary)? != Some(source.as_path()) {
            return Err(AppError::new(
                "worktree_unverified",
                "Git did not identify the current checkout",
            ));
        }
        if let Some(root) = boundary {
            crate::scope::ensure_project_path(&source, root)?;
        }
        if let Ok(global) = crate::scope::global_lwc_root()
            && let Some(home) = global.parent().and_then(|path| path.canonicalize().ok())
            && (home == source || home == target)
        {
            return Err(AppError::new(
                "worktree_path_invalid",
                "a worktree Wiki must be distinct from the global Wiki",
            ));
        }
        let target_top = rev_path(&target, "--show-toplevel")?;
        if fs::canonicalize(&target_top)? != target {
            return Err(AppError::new(
                "worktree_path_invalid",
                "select the exact target checkout root",
            ));
        }
        let common_dir = rev_path(&source, "--git-common-dir")?.canonicalize()?;
        if common_dir != rev_path(&target, "--git-common-dir")?.canonicalize()? {
            return Err(AppError::new(
                "worktree_family_mismatch",
                "checkouts have different Git common directories",
            ));
        }

        // A copied .git pointer is insufficient. Both roots must be registered
        // with this repository. NUL framing preserves spaces and newlines.
        let mut registered = [false; 2];
        let listing = git(&source, &["worktree", "list", "--porcelain", "-z"])?;
        for entry in listing.split(|&byte| byte == 0) {
            if let Some(raw) = entry.strip_prefix(b"worktree ") {
                let path = git_path(raw)?;
                registered[0] |= path == source_top || path == source;
                registered[1] |= path == target_top || path == target;
            }
        }
        if registered != [true, true] {
            return Err(AppError::new(
                "worktree_unverified",
                "both checkouts must be registered in the local repository",
            ));
        }
        Ok(Self {
            source,
            target,
            common_dir,
        })
    }

    pub(crate) fn shared_database(&self) -> Result<PathBuf> {
        let store = explicit_project_store(&self.target)?;
        if !store.path.is_file() {
            return Err(AppError::new(
                "store_not_found",
                "shared checkout has no Wiki database",
            ));
        }
        Ok(store.path)
    }
}

pub(crate) fn preflight(
    cwd: &Path,
    requested: &Path,
    shared_wiki: Option<&Path>,
    offset: usize,
    limit: usize,
) -> Result<Value> {
    let family = Family::verify(cwd, requested)?;
    let local = explicit_project_store(&family.source)?.path;
    let target = explicit_project_store(&family.target)?.path;
    let shared = shared_wiki
        .map(|owner| Family::verify(cwd, owner)?.shared_database())
        .transpose()?;
    // Always inspect an existing physical source, even while reading another
    // Wiki by explicit binding. Its private events can otherwise be hidden.
    let source = if local.try_exists()? {
        local.clone()
    } else if let Some(shared) = &shared {
        shared.clone()
    } else {
        init_store_path(Scope::Project, &family.source)?.path
    };
    let open = |path: &Path| -> Result<Option<Store>> {
        if path.try_exists()? {
            Ok(Some(Store::open_worktree_snapshot(path)?))
        } else {
            Ok(None)
        }
    };
    let source_store = open(&source)?;
    let same = source == target && source_store.is_some();
    let target_store = if same { None } else { open(&target)? };
    let mut coverage = memory_event_coverage(
        source_store.as_ref(),
        target_store.as_ref(),
        same,
        offset,
        limit,
    )?;
    let read_cwd = source.parent().and_then(Path::parent);
    if let Some(items) = coverage.get_mut("evidence").and_then(Value::as_array_mut) {
        for item in items {
            let id = &item["event_id"];
            // Pin a physical family Wiki even when this checkout has a team-space binding.
            item["read_args"] = if source == local || shared.as_ref() == Some(&source) {
                json!([
                    "--scope",
                    "project",
                    "--shared-wiki",
                    read_cwd,
                    "memory",
                    "show",
                    id
                ])
            } else {
                json!(["--scope", "project", "memory", "show", id])
            };
        }
    }
    Ok(json!({
        "source": {
            "checkout": family.source, "database": source, "initialized": source_store.is_some(),
            "read_cwd": read_cwd, "local_database": local, "shared_wiki": shared
        },
        "target": {
            "checkout": family.target, "database": target, "initialized": same || target_store.is_some(),
            "read_cwd": family.target
        },
        "git_common_dir": family.common_dir, "same_database": same,
        "memory_events": coverage
    }))
}
