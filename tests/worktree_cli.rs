use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

struct World {
    _temp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    main: PathBuf,
    nested: PathBuf,
    external: PathBuf,
}

fn arg(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn git(cwd: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(cwd)
        .args([
            "-c",
            "user.name=B3",
            "-c",
            "user.email=b3@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

impl World {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let main = root.join("main");
        let nested = main.join(".worktrees/nested");
        let external = root.join("external checkout");
        let home = root.join("home");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&main).unwrap();
        git(&main, &["init", "-q"]);
        fs::write(main.join("tracked.rs"), "old").unwrap();
        git(&main, &["add", "tracked.rs"]);
        git(&main, &["commit", "-qm", "first"]);
        for path in ["../external checkout", ".worktrees/nested"] {
            git(&main, &["worktree", "add", "--detach", path, "HEAD"]);
        }
        fs::write(main.join("tracked.rs"), "new").unwrap();
        git(&main, &["commit", "-qam", "second"]);
        let world = Self {
            _temp: temp,
            root,
            home,
            main,
            nested,
            external,
        };
        world.ok(&world.main, &["init", "--no-git-exclude"]);
        world
    }

    fn command(&self, cwd: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lwc"));
        command
            .current_dir(cwd)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env_remove("LWC_PROJECT_ROOT");
        command
    }

    fn ok(&self, cwd: &Path, args: &[&str]) -> Value {
        let out = self.command(cwd).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn error(&self, cwd: &Path, args: &[&str]) -> String {
        failure(self.command(cwd).args(args).output().unwrap())
    }

    fn remember(&self, cwd: &Path, name: &str) -> String {
        let event = json!({"type":"observation","context":name,"observed":[name]});
        self.ok(cwd, &["remember", "--json", &event.to_string()])["event"]["id"]
            .as_str()
            .unwrap()
            .into()
    }
}

fn failure(out: Output) -> String {
    assert!(
        !out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    serde_json::from_slice::<Value>(&out.stderr).unwrap()["error"]["code"]
        .as_str()
        .unwrap()
        .into()
}

fn database_bytes(cwd: &Path) -> Vec<Option<Vec<u8>>> {
    ["wiki.db", "wiki.db-wal", "wiki.db-shm"]
        .map(|name| {
            let path = cwd.join(".lwc").join(name);
            path.exists().then(|| fs::read(path).unwrap())
        })
        .into()
}

fn index(checkout: &Path) {
    let directory = checkout.join(".lwc/codegraph");
    fs::create_dir_all(&directory).unwrap();
    let bytes = fs::read(checkout.join("tracked.rs")).unwrap();
    let hash: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let db = Connection::open(directory.join("codegraph.db")).unwrap();
    db.execute(
        "CREATE TABLE files(path TEXT PRIMARY KEY, content_hash TEXT)",
        [],
    )
    .unwrap();
    db.execute("INSERT INTO files VALUES('tracked.rs',?1)", [hash])
        .unwrap();
}

#[test]
fn checkout_selects_its_own_index_even_while_reading_shared_knowledge() {
    let w = World::new();
    let event = w.remember(&w.main, "main-only");
    index(&w.main);
    assert_eq!(
        w.ok(&w.main, &["cg", "check", "tracked.rs", "--require-fresh"])["fresh"],
        true
    );
    let before = database_bytes(&w.main);
    for sibling in [&w.nested, &w.external] {
        let cwd = sibling.join("subdir");
        fs::create_dir(&cwd).unwrap();
        assert_eq!(
            w.error(&cwd, &["memory", "show", &event]),
            "store_not_found"
        );
        let shared = ["--shared-wiki", arg(&w.main)];
        let read = w.ok(&cwd, &[shared[0], shared[1], "memory", "show", &event]);
        assert_eq!(read["event"]["context"], "main-only");
        assert_eq!(
            Path::new(read["wiki_binding"]["database"].as_str().unwrap()),
            w.main.join(".lwc").join("wiki.db")
        );
        assert_eq!(read["wiki_binding"]["access"], "read_only");
        let status = w.ok(&cwd, &[shared[0], shared[1], "cg", "status"]);
        assert_eq!(Path::new(status["checkout"].as_str().unwrap()), sibling);
        assert_eq!(
            w.error(&cwd, &["cg", "check", "tracked.rs", "--require-fresh"]),
            "codegraph_freshness_unproven"
        );
        assert_eq!(
            w.error(
                &cwd,
                &[shared[0], shared[1], "search", "main-only", "--record"]
            ),
            "shared_wiki_read_only"
        );
        assert_eq!(
            w.error(&cwd, &[shared[0], shared[1], "init"]),
            "shared_wiki_read_only"
        );
        assert!(!sibling.join(".lwc").exists());
    }
    index(&w.nested);
    assert_eq!(
        w.ok(&w.nested, &["cg", "check", "tracked.rs", "--require-fresh"])["fresh"],
        true
    );
    fs::write(w.nested.join("tracked.rs"), "dirty").unwrap();
    assert_eq!(
        w.ok(&w.nested, &["cg", "check", "tracked.rs"])["files"][0]["state"],
        "stale"
    );
    assert_eq!(database_bytes(&w.main), before);
}

#[test]
fn explicit_boundaries_and_unrelated_nested_repositories_stay_isolated() {
    let w = World::new();
    let independent = w.main.join("child-repo");
    fs::create_dir(&independent).unwrap();
    git(&independent, &["init", "-q"]);
    assert_eq!(w.error(&independent, &["context"]), "store_not_found");
    assert_eq!(
        w.error(&independent, &["--shared-wiki", arg(&w.main), "context"]),
        "worktree_family_mismatch"
    );
    assert_eq!(
        w.error(
            &w.nested,
            &["worktree", "preflight", "--target", "ssh://other/project"]
        ),
        "worktree_path_invalid"
    );
    // The current root may authorize a narrower subdirectory inside a Git checkout.
    let inner = w.nested.join("bounded");
    fs::create_dir(&inner).unwrap();
    let out = w
        .command(&inner)
        .env("LWC_PROJECT_ROOT", &inner)
        .args(["cg", "status"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        Path::new(
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["checkout"]
                .as_str()
                .unwrap()
        ),
        inner
    );
    let denied = w
        .command(&w.nested)
        .env("LWC_PROJECT_ROOT", &w.nested)
        .args(["--shared-wiki", arg(&w.main), "context"])
        .output()
        .unwrap();
    assert_eq!(failure(denied), "project_root_escape");
    let scoped = w
        .command(&w.nested)
        .env("LWC_PROJECT_ROOT", &w.main)
        .args(["context"])
        .output()
        .unwrap();
    assert!(
        scoped.status.success(),
        "explicit Wiki authority remains usable"
    );
    let out = w
        .command(&w.nested)
        .env("LWC_PROJECT_ROOT", &w.main)
        .args(["cg", "status"])
        .output()
        .unwrap();
    assert_eq!(
        Path::new(
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["checkout"]
                .as_str()
                .unwrap()
        ),
        w.nested
    );

    // Copying a real gitdir pointer cannot register another directory in the family.
    let fake = w.root.join("unregistered");
    fs::create_dir(&fake).unwrap();
    fs::copy(w.external.join(".git"), fake.join(".git")).unwrap();
    assert!(matches!(
        w.error(&w.main, &["--shared-wiki", arg(&fake), "context"])
            .as_str(),
        "worktree_unverified" | "worktree_path_invalid"
    ));
}

#[cfg(unix)]
#[test]
fn forwarded_queries_require_the_selected_checkouts_index() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new();
    index(&w.main);
    let runtime = w.root.join("cg-fixture");
    fs::write(&runtime, "#!/bin/sh\npwd -P\n").unwrap();
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
    let query = || {
        w.command(&w.nested)
            .env("LWC_CODEGRAPH_BINARY", &runtime)
            .args(["--shared-wiki", arg(&w.main), "cg", "query", "symbol"])
            .output()
            .unwrap()
    };
    assert_eq!(failure(query()), "codegraph_index_missing");
    index(&w.nested);
    let out = query();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        Path::new(std::str::from_utf8(&out.stdout).unwrap().trim_end()),
        w.nested
    );
}

#[test]
fn preflight_reads_the_physical_source_and_checks_portable_event_contents() {
    let w = World::new();
    let target = arg(&w.main);
    let check = ["worktree", "preflight", "--target", target];
    assert_eq!(
        w.ok(&w.external, &check)["memory_events"]["status"],
        "source_missing"
    );
    let bound = [
        "--shared-wiki",
        target,
        "worktree",
        "preflight",
        "--target",
        target,
    ];
    assert_eq!(w.ok(&w.external, &bound)["same_database"], true);
    w.ok(&w.external, &["init", "--no-git-exclude"]);
    let first = w.remember(&w.external, "target-needs-this");
    let second = w.remember(&w.external, "another-event");
    let before = [database_bytes(&w.external), database_bytes(&w.main)];
    let packet = w.ok(&w.external, &bound);
    assert_eq!(packet["same_database"], false);
    assert_eq!(packet["memory_events"]["missing"], 2);
    assert_eq!(packet["memory_events"]["status"], "incomplete");
    assert_eq!(
        [database_bytes(&w.external), database_bytes(&w.main)],
        before
    );
    for (offset, id) in [0, 1].into_iter().zip({
        let mut ids = [first.as_str(), second.as_str()];
        ids.sort();
        ids
    }) {
        let page = w.ok(
            &w.external,
            &[
                "worktree",
                "preflight",
                "--target",
                target,
                "--offset",
                &offset.to_string(),
                "--limit",
                "1",
            ],
        );
        let evidence = &page["memory_events"]["evidence"][0];
        assert_eq!(evidence["event_id"], id);
        assert_eq!(page["memory_events"]["has_more"], offset == 0);
        let args: Vec<_> = evidence["read_args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let read = w.ok(
            Path::new(page["source"]["read_cwd"].as_str().unwrap()),
            &args,
        );
        assert_eq!(read["event"]["id"], id);
    }

    let archive = w.root.join("events.lwc.zst");
    w.ok(&w.external, &["compress", arg(&archive)]);
    w.ok(&w.main, &["merge", arg(&archive)]);
    let covered = w.ok(&w.external, &check);
    assert_eq!(covered["memory_events"]["status"], "complete");
    assert_eq!(covered["memory_events"]["covered"], 2);
    w.ok(
        &w.external,
        &[
            "memory",
            "feedback",
            &first,
            "--signal",
            "useful",
            "--reason",
            "source-only feedback",
        ],
    );
    let delta = w.ok(&w.external, &check);
    assert_eq!(delta["memory_events"]["different"], 1);
    assert_eq!(
        delta["memory_events"]["evidence"][0]["differing_fields"],
        json!(["feedback"])
    );
    assert_eq!(delta["memory_events"]["evidence"][0]["event_id"], first);
    assert_ne!(
        delta["memory_events"]["evidence"][0]["source_digest"],
        delta["memory_events"]["evidence"][0]["target_digest"]
    );
}

#[test]
fn mcp_shared_explore_obeys_the_host_workspace() {
    let w = World::new();
    fs::write(w.main.join("note.md"), "worktree knowledge").unwrap();
    w.ok(
        &w.main,
        &[
            "page",
            "put",
            "ownership",
            "--title",
            "Ownership",
            "--file",
            "note.md",
            "--provenance",
            "agent-observed",
        ],
    );
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"lwc_explore",
        "arguments":{"projectPath":w.external,"sharedWiki":w.main,"query":"ownership"}}});
    for workspace in [&w.root, &w.external] {
        let mut child = w
            .command(workspace)
            .args(["serve", "--mcp"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        let result = serde_json::from_slice::<Value>(&out.stdout).unwrap();
        if workspace == &w.root {
            let content: Value =
                serde_json::from_str(result["result"]["content"][0]["text"].as_str().unwrap())
                    .unwrap();
            assert_eq!(
                content["memory"]["pages"][0]["slug"], "ownership",
                "{result}"
            );
        } else {
            assert_eq!(result["result"]["isError"], true);
            assert!(
                result
                    .to_string()
                    .contains("project_path_outside_workspace")
            );
        }
    }
}

#[test]
fn shared_queries_never_migrate_a_legacy_owner() {
    let w = World::new();
    // A version that normal CLI queries would attempt to migrate.
    let db = Connection::open(w.main.join(".lwc/wiki.db")).unwrap();
    db.pragma_update(None, "user_version", 11).unwrap();
    drop(db);
    let before = database_bytes(&w.main);
    assert_eq!(
        w.error(&w.external, &["--shared-wiki", arg(&w.main), "context"]),
        "store_hook_unavailable"
    );
    assert_eq!(database_bytes(&w.main), before);
    assert!(!w.external.join(".lwc").exists());
}
