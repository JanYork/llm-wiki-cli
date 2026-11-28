use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    process::Command,
    thread,
};
use tempfile::tempdir;

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(path)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=unused-fixture-hooks",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn commit(path: &Path, message: &str) -> String {
    git(path, &["commit", "--allow-empty", "-m", message]);
    git(path, &["rev-parse", "HEAD"])
}

fn repo(path: &Path) -> String {
    fs::create_dir(path).unwrap();
    git(path, &["init", "-b", "develop"]);
    commit(path, "initial")
}

fn matrix(path: &Path, manifest: &Value, args: &[&str]) -> Value {
    fs::write(
        path.join("matrix.json"),
        serde_json::to_vec(manifest).unwrap(),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lwc"))
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .current_dir(path)
        .args(["version-matrix", "--manifest", "matrix.json"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!path.join(".lwc").exists());
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn identifies_only_missing_hotfix_and_overlapping_live_owners() {
    let root = tempdir().unwrap();
    let path = root.path().join("service");
    let old = repo(&path);
    git(&path, &["branch", "release"]);
    let fix = commit(&path, "hotfix");
    for branch in ["test", "production"] {
        git(&path, &["branch", branch]);
    }
    let tip = commit(&path, "later develop change");
    let branches = ["develop", "test", "production", "release"];
    let targets: Vec<_> = branches
        .iter()
        .map(|b| {
            json!({"repo":"svc","branch":b,"source":"git",
        "baseline":{"sha":fix,"observed_at":"2020-01-01T00:00:00Z"}})
        })
        .collect();
    let claim =
        |task: &str, who: &str, tree: &str, end: &str, recovery: &str, released: Option<&str>| {
            json!({
        "task":task,"owner":who,"checkout":tree,"claimed_at":"2020-01-01T00:00:00Z",
        "expires_at":end,"released_at":released,"recovery":recovery})
        };
    let live = "2099-01-01T00:00:00Z";
    let manifest = json!({"task":"hotfix","owner":"coordinator","repositories":{"svc":{"checkout":"service"}},
        "environments":{"backflow":{"combination":{"svc":fix},"targets":targets}},
        "claims":[claim("hotfix","one","service",live,"normal",None),claim("other","two","service/.",live,"interrupted",None),
            claim("old","three","service","2021-01-01T00:00:00Z","unknown",None),
            claim("done","four","service",live,"resumed",Some("2020-01-02T00:00:00Z"))]});
    let result = matrix(root.path(), &manifest, &[]);
    let rows = result["environments"]["backflow"]["targets"]
        .as_array()
        .unwrap();
    let missing: Vec<_> = rows
        .iter()
        .filter(|r| r["inclusion"] != "included")
        .collect();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0]["branch"], "release");
    assert_eq!(missing[0]["inclusion"], "missing");
    assert_eq!(missing[0]["tip"], old);
    assert_eq!(rows[0]["tip"], tip);
    assert_eq!(rows[0]["baseline_status"], "changed");
    assert_eq!(rows[1]["baseline_status"], "unchanged");
    let tree = &result["worktrees"][0];
    assert_eq!(result["worktrees"].as_array().unwrap().len(), 1);
    assert_eq!(tree["active_owners"], json!(["one", "two"]));
    assert_eq!(tree["conflict"], true);
    assert_eq!(tree["claims"][1]["declaration"]["recovery"], "interrupted");
    assert_eq!(tree["claims"][2]["state"], "expired");
    assert_eq!(tree["claims"][3]["state"], "released");
}

#[test]
fn checks_gitlinks_at_observed_host_revision_and_links_only_authorized_metadata() {
    let root = tempdir().unwrap();
    let host = root.path().join("host");
    let a = root.path().join("a");
    let b = root.path().join("b");
    repo(&host);
    let a1 = repo(&a);
    let a2 = commit(&a, "required A");
    repo(&b);
    let b1 = commit(&b, "required B");
    git(
        &host,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{a1},modules/a"),
        ],
    );
    git(
        &host,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{b1},modules/b"),
        ],
    );
    let host_tip = commit(&host, "publish combination");
    // Staged repair must not be confused with the pin in the observed commit.
    git(
        &host,
        &[
            "update-index",
            "--cacheinfo",
            &format!("160000,{a2},modules/a"),
        ],
    );
    let combination = json!({"host":host_tip,"a":a2,"b":b1});
    let manifest = json!({"task":"combo","owner":"architect","repositories":{"host":{"checkout":"host"},"a":{"checkout":"a"},"b":{"checkout":"b"}},
        "environments":{"test":{"combination":combination,"targets":[
            {"repo":"host","branch":"develop","source":"git","pins":{"modules/a":"a","modules/b":"b"}},
            {"repo":"a","branch":"develop","source":"git"},{"repo":"b","branch":"develop","source":"git"}],
            "receipts":[{"kind":"verified_combination","reference":"opaque:revision-1"},
                {"kind":"business_test","reference":"opaque:revision-2"},
                {"kind":"release_artifact","reference":"opaque:revision-3"}]}}});
    let index = json!({"opaque:revision-1":{"kind":"verified_combination","task":"combo","environment":"test",
        "outcome":"passed","observed_at":"2020-01-01T00:00:00Z","combination":combination},
        "opaque:revision-2":{"kind":"business_test","task":"combo","environment":"production",
        "outcome":"failed","observed_at":"2020-01-01T00:00:00Z"},
        "opaque:revision-3":{"kind":"release_artifact","task":"combo","environment":"test",
        "outcome":"published","observed_at":"2020-01-01T00:00:00Z","artifact_sha256":"a".repeat(64)}});
    fs::write(root.path().join("public.json"), index.to_string()).unwrap();
    let result = matrix(root.path(), &manifest, &["--receipt-index", "public.json"]);
    let env = &result["environments"]["test"];
    assert!(
        env["targets"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["inclusion"] == "included")
    );
    let pins = &env["targets"][0]["pins"];
    assert_eq!(pins["modules/a"]["status"], "mismatch");
    assert_eq!(pins["modules/a"]["expected"], a2);
    assert_eq!(pins["modules/a"]["actual"], a1);
    assert_eq!(pins["modules/b"]["status"], "matched");
    assert_eq!(env["receipts"][0]["combination_status"], "matched");
    assert_eq!(env["receipts"][1]["status"], "unknown");
    assert!(env["receipts"][1].get("outcome").is_none());
    assert_eq!(env["receipts"][2]["artifact_sha256"], "a".repeat(64));
    assert_eq!(
        matrix(root.path(), &manifest, &[])["environments"]["test"]["receipts"][0]["status"],
        "unknown"
    );
    let mut private = index;
    private["opaque:revision-1"]["private_body"] = json!("private-marker");
    fs::write(root.path().join("public.json"), private.to_string()).unwrap();
    let denied = matrix(root.path(), &manifest, &["--receipt-index", "public.json"]);
    assert_eq!(
        denied["environments"]["test"]["receipts"][0]["status"],
        "unknown"
    );
    assert!(!denied.to_string().contains("private-marker"));
}

#[test]
fn observes_authorized_gitea_branch_without_fetch_and_reports_disconnection() {
    let root = tempdir().unwrap();
    let sha = repo(&root.path().join("repo"));
    let manifest = json!({"task":"remote","owner":"operator","repositories":{"svc":{"checkout":"repo","gitea_repo":"team/service"}},
        "environments":{"test":{"combination":{"svc":sha},"targets":[{"repo":"svc","branch":"hot/fix","source":"gitea"}]}}});
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let response =
        json!({"name":"hot/fix","commit":{"id":sha},"private_body":"private-marker"}).to_string();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut request = String::new();
        reader.read_line(&mut request).unwrap();
        assert_eq!(
            request,
            "GET /api/v1/repos/team/service/branches/hot%2Ffix HTTP/1.1\r\n"
        );
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            assert!(!line.to_lowercase().starts_with("authorization:"));
        }
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        )
        .unwrap();
    });
    let row = |v: Value| v["environments"]["test"]["targets"][0].clone();
    assert_eq!(
        row(matrix(root.path(), &manifest, &[]))["reason"],
        "gitea_not_authorized"
    );
    let live = row(matrix(root.path(), &manifest, &["--gitea", &origin]));
    assert_eq!(live["inclusion"], "included");
    server.join().unwrap();
    assert!(!live.to_string().contains("private-marker"));
    let offline = row(matrix(root.path(), &manifest, &["--gitea", &origin]));
    assert_eq!(offline["branch_status"], "unknown");
    assert_eq!(offline["inclusion"], "unknown");
    assert!(offline["tip"].is_null());
    assert!(offline["observed_at"].is_string());
}

#[test]
fn separates_missing_local_branch_from_unavailable_commit_and_uninitialized_child() {
    let root = tempdir().unwrap();
    let host = root.path().join("host");
    repo(&host);
    fs::create_dir(host.join("child")).unwrap();
    let absent = "0000000000000000000000000000000000000001";
    let manifest = json!({"task":"partial","owner":"reviewer",
        "repositories":{"host":{"checkout":"host"},"child":{"checkout":"host/child"}},
        "environments":{"prod":{"combination":{"host":absent,"child":absent},"targets":[
          {"repo":"host","branch":"develop","source":"git"},
          {"repo":"host","branch":"release","source":"git"},
          {"repo":"child","branch":"develop","source":"git"}]}}});
    let result = matrix(root.path(), &manifest, &[]);
    let rows = &result["environments"]["prod"]["targets"];
    assert_eq!(rows[0]["branch_status"], "observed");
    assert_eq!(rows[0]["inclusion"], "unknown");
    assert_eq!(rows[0]["inclusion_reason"], "commit_unavailable");
    assert_eq!(rows[1]["branch_status"], "missing");
    assert_eq!(rows[2]["branch_status"], "unknown");
    assert_eq!(rows[2]["reason"], "checkout_unavailable");
}
