use super::{compact_readiness, readiness_for_store};
use crate::{
    codegraph,
    error::{AppError, Result},
    scope::{self, Scope, StorePath},
    store::Store,
};
use serde_json::{Value, json};
use std::{path::Path, process::Command};

pub(crate) fn doctor(cwd: &Path, context: Option<&str>, verbose: bool) -> Result<Value> {
    doctor_for_store(
        cwd,
        context,
        verbose,
        scope::init_store_path(Scope::Project, &cwd.canonicalize()?)?,
        "cli",
    )
}

pub(crate) fn doctor_explicit(project: &Path, context: Option<&str>) -> Result<Value> {
    doctor_for_store(
        project,
        context,
        true,
        scope::explicit_project_store(project)?,
        "mcp",
    )
}

pub(crate) fn worktree_head(directory: Option<&Path>) -> Option<String> {
    git(directory?, &["rev-parse", "HEAD"])
}

fn git(directory: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .current_dir(directory)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn doctor_for_store(
    cwd: &Path,
    context: Option<&str>,
    verbose: bool,
    checkout_store: StorePath,
    client: &str,
) -> Result<Value> {
    let selected = scope::selected_space()?;
    let wiki = selected.as_ref().map_or_else(
        || checkout_store.clone(),
        |path| StorePath::new(Scope::Project, path.clone()),
    );
    let graph_store = if client == "mcp" {
        checkout_store.clone()
    } else {
        scope::code_store(cwd)?
    };
    let cg = codegraph::status_at(&graph_store, cwd, None)?;
    let mut value = readiness_for_store(cwd, None, None, &wiki, Some(&cg))?;
    value["access"] = json!({
        "observed_entry": if client == "mcp" { "lwc_inspect" } else { "cli" },
        "native_tool_visibility": if client == "mcp" { "lwc_inspect observed" } else { "unknown" },
        "cli_entry": "lwc doctor --verbose",
        "inspect_client_configuration": "lwc agent status --target auto --location global",
        "lwc_memory_store": wiki.path,
        "client_file_memory": "managed separately by the client"
    });
    let checkout = graph_store.checkout();
    let git_root = git(cwd, &["rev-parse", "--show-toplevel"]);
    let git_head = git(cwd, &["rev-parse", "HEAD"]);
    let canonical_git = git_root
        .as_deref()
        .and_then(|root| Path::new(root).canonicalize().ok());
    let canonical_checkout = checkout.canonicalize().ok();
    let roots = canonical_git.as_deref().zip(canonical_checkout.as_deref());
    let same_checkout = roots.map(|(git, cg)| git == cg);
    let checkout_head = if same_checkout == Some(true) {
        git_head.clone()
    } else {
        git(checkout, &["rev-parse", "HEAD"])
    };
    let same_version = git_head
        .as_ref()
        .zip(checkout_head.as_ref())
        .map(|(a, b)| a == b);
    let wiki_root = wiki.path.parent().expect("Wiki database directory");
    let wiki_selection = if selected.is_some() {
        "joined_space"
    } else if !wiki.path.is_file() {
        "uninitialized"
    } else if roots.is_some_and(|(git, cg)| git != cg && git.starts_with(cg)) {
        "ancestor_checkout"
    } else {
        "local_checkout"
    };

    value["project"] = json!({
        "shell_root": cwd, "client":client, "lwc_version":env!("CARGO_PKG_VERSION"), "checkout":checkout, "wiki_database":wiki.path,
        "git_root":git_root, "git_head":git_head, "wiki_root":wiki_root, "wiki_selection":wiki_selection,
        "cg_root":cg["checkout"], "cg_index":cg["index"], "cg_checkout_head":checkout_head,
        "git_matches_cg_checkout":same_checkout, "git_matches_cg_checkout_head":same_version,
        "git_common_dir":git(checkout, &["rev-parse", "--path-format=absolute", "--git-common-dir"]),
        "shell_git_common_dir":git(cwd, &["rev-parse", "--path-format=absolute", "--git-common-dir"]),
        "head":checkout_head, "working_tree":git(checkout, &["status","--porcelain=v1","--untracked-files=normal"]),
        "authorization":"current_workspace_only",
    });
    value["code_graph"] = cg;
    value["agent_context"] = json!({"status":"unbound"});
    let snapshot = wiki.path.is_file().then(|| {
        let store = Store::open_for_hook("project", &wiki.path)?;
        store.begin_hook_snapshot()?;
        Ok::<_, AppError>(store)
    });
    let access = match &snapshot {
        Some(Ok(store)) => store.remember_access(value["memory"]["enabled"] == true)?,
        Some(Err(error)) => json!({
            "read":"unknown", "write":"unknown", "basis":"read_only_snapshot_unavailable",
            "error":{"code":error.code,"message":error.message,"details":error.details}
        }),
        None => json!({"read":"unavailable","write":"unavailable","basis":"wiki_not_initialized"}),
    };
    value["project"]["memory_access"] = access;
    let cli = if selected.is_some() {
        "lwc --scope project --space <same-joined-space> remember --json -"
    } else {
        "lwc --scope project remember --json -"
    };
    value["project"]["remember_entrypoint"] = json!({
        "cli":cli, "mcp_tool":"lwc_core", "preserve_space_selection":selected.is_some(), "mcp_args":["remember","--json","-"],
        "fallback":"Keep the evidence in its authorized source file until an authorized writer can record it."
    });
    if let Some(context) = context {
        if let Some(store) = snapshot {
            value["plan"] = store?.tracked_plan(context)?;
        }
        value["agent_context"] = json!({"status":"explicit_context", "context_id":context});
    }
    Ok(if verbose {
        value
    } else {
        compact_readiness(&value)
    })
}
