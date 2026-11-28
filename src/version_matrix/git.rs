use super::{Observation, oid};
use std::{
    path::Path,
    process::{Command, Output, Stdio},
};

fn git(repo: &Path, args: &[&str]) -> Option<Output> {
    Command::new("git")
        .current_dir(repo)
        .args([
            "--no-optional-locks",
            "--literal-pathspecs",
            "--no-replace-objects",
        ])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .ok()
}

fn output(repo: &Path, args: &[&str]) -> Option<String> {
    let out = git(repo, args)?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

pub(super) fn checkout(path: &Path) -> bool {
    // Git normally walks up from a missing/uninitialized submodule into its Host.
    output(path, &["rev-parse", "--show-toplevel"])
        .and_then(|root| {
            Path::new(root.trim_end_matches(['\r', '\n']))
                .canonicalize()
                .ok()
        })
        .zip(path.canonicalize().ok())
        .is_some_and(|(root, requested)| root == requested)
}

pub(super) fn branch(repo: &Path, name: &str) -> Observation {
    let reference = format!("refs/heads/{name}");
    let Some(output) = git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            &reference,
        ],
    ) else {
        return Observation::Unknown("git_read_failed");
    };
    if !output.status.success() || !output.stderr.is_empty() {
        return Observation::Unknown("git_read_failed");
    }
    let Ok(rows) = String::from_utf8(output.stdout) else {
        return Observation::Unknown("invalid_tip");
    };
    for row in rows.lines() {
        if let Some((r, sha)) = row.split_once(' ')
            && r == reference
        {
            return if oid(sha) {
                Observation::Found(sha.to_owned())
            } else {
                Observation::Unknown("invalid_tip")
            };
        }
    }
    Observation::Missing
}

pub(super) fn valid_branch(name: &str) -> bool {
    !name.is_empty()
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name
            .bytes()
            .any(|b| b <= b' ' || b == 127 || b"~^:?*[\\".contains(&b))
        && name
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

pub(super) fn contains(
    repo: &Path,
    expected: &str,
    tip: &str,
) -> (&'static str, Option<&'static str>) {
    for sha in [expected, tip] {
        if output(repo, &["cat-file", "-t", sha])
            .as_deref()
            .map(str::trim_end)
            != Some("commit")
        {
            return ("unknown", Some("commit_unavailable"));
        }
    }
    match git(repo, &["merge-base", "--is-ancestor", expected, tip]).and_then(|o| o.status.code()) {
        Some(0) => ("included", None),
        Some(1) => match output(repo, &["rev-parse", "--is-shallow-repository"])
            .as_deref()
            .map(str::trim_end)
        {
            Some("false") => ("missing", None),
            _ => ("unknown", Some("incomplete_history")),
        },
        _ => ("unknown", Some("ancestry_unavailable")),
    }
}

pub(super) fn pin(repo: &Path, tip: &str, path: &str) -> Observation {
    let Some(out) = output(repo, &["ls-tree", "-z", tip, "--", path]) else {
        return Observation::Unknown("tree_unavailable");
    };
    if out.is_empty() {
        return Observation::Missing;
    }
    let Some((metadata, actual)) = out.strip_suffix('\0').and_then(|s| s.split_once('\t')) else {
        return Observation::Unknown("invalid_tree_entry");
    };
    if actual != path {
        return Observation::Unknown("unexpected_tree_path");
    }
    match metadata.strip_prefix("160000 commit ") {
        Some(sha) if oid(sha) => Observation::Found(sha.to_owned()),
        _ => Observation::Missing,
    }
}
