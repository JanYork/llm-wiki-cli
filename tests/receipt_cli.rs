use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Instant,
};

struct World {
    root: tempfile::TempDir,
    project: PathBuf,
    home: PathBuf,
}
impl World {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("checkout");
        let home = root.path().join("home");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&home).unwrap();
        let w = Self {
            root,
            project,
            home,
        };
        w.ok(&["init"]);
        w
    }
    fn run_in(&self, cwd: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_lwc"))
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("LWC_PROJECT_ROOT", cwd)
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap()
    }
    fn run(&self, args: &[&str]) -> Output {
        self.run_in(&self.project, args)
    }
    fn ok(&self, args: &[&str]) -> Value {
        parsed(self.run(args))
    }
    fn record(&self, m: &Value) -> Value {
        self.ok(&["receipt", "record", "--json", &m.to_string()])
    }
    fn error(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        assert!(!out.status.success());
        serde_json::from_slice::<Value>(&out.stderr).unwrap()["error"].clone()
    }
}
fn parsed(out: Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn data(id: &str) -> Value {
    json!({"id":id,"version":1,"task":"C30","owner":"voice-owner","owner_file":"owners/voice.json",
        "repo":"Voice","branch":"main","sha":"a".repeat(40),"environment":"TEST","entry":"natural-sample",
        "kind":"acceptance","at":"2026-11-27T20:00:00+08:00","state":"pending","result":"awaiting-sample",
        "evidence_id":"private-ops-42","evidence_sha256":"b".repeat(64)})
}
fn advance(m: &mut Value, previous: &Value) {
    m["version"] = json!(previous["version"].as_u64().unwrap() + 1);
    m["supersedes"] = json!([previous["reference"]]);
}

#[test]
fn json_output_exits_quietly_when_the_reader_closes_the_pipe() {
    let w = World::new();
    for args in [&["doctor"][..], &["receipt", "brief", "--short"]] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_lwc"))
            .current_dir(&w.project)
            .env("HOME", &w.home)
            .env("USERPROFILE", &w.home)
            .env("LWC_PROJECT_ROOT", &w.project)
            .args(args)
            .stdout(writer)
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{args:?}: {output:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn json_output_reports_write_errors_for_an_unwritable_destination() {
    use std::{os::fd::OwnedFd, os::unix::net::UnixDatagram};

    let w = World::new();
    // A valid descriptor with no peer rejects writes without producing EPIPE.
    let destination = OwnedFd::from(UnixDatagram::unbound().unwrap());
    let output = Command::new(env!("CARGO_BIN_EXE_lwc"))
        .current_dir(&w.project)
        .env("HOME", &w.home)
        .env("LWC_PROJECT_ROOT", &w.project)
        .arg("doctor")
        .stdout(destination)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], "io_error");
}

#[test]
fn matrix_reads_a_content_addressed_receipt_directly_from_its_owner() {
    let w = World::new();
    let mut meta = data("tested-combination");
    meta["kind"] = json!("verified_combination");
    meta["state"] = json!("verified");
    meta["result"] = json!("passed");
    let commits = json!({"Voice": meta["sha"], "Host":"b".repeat(40)});
    meta["combination"] = commits.clone();
    let version = w.record(&meta)["receipt"].clone();
    let matrix = json!({"task":"C30","owner":"release",
        "repositories":{"Host":{"checkout":"."},"Voice":{"checkout":"./voice"}},
        "environments":{"TEST":{"combination":commits,"targets":[{"repo":"Host","branch":"test","source":"git"}],
        "receipts":[{"reference":version["reference"],"kind":"verified_combination"}]}}});
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("matrix.json");
    std::fs::write(&path, matrix.to_string()).unwrap();
    let report = w.ok(&["version-matrix", "--manifest", path.to_str().unwrap()]);
    let evidence = &report["environments"]["TEST"]["receipts"][0];
    assert_eq!(evidence["reference"], version["reference"]);
    assert_eq!(evidence["outcome"], "passed");
    assert_eq!(evidence["combination_status"], "matched");
}

#[test]
fn c30_pending_to_fifteen_preserves_identity_history_and_offline_verification() {
    let w = World::new();
    let first = data("voice-final");
    let v1 = w.record(&first)["receipt"].clone();
    let mut next = first.clone();
    advance(&mut next, &v1);
    next["state"] = json!("verified");
    next["result"] = json!("15/15");
    next["at"] = json!("2026-11-28T09:01:00+08:00");
    next["owner"] = json!("验收责任人");
    let v2 = w.record(&next)["receipt"].clone();
    assert_ne!(v1["reference"], v2["reference"]);
    assert_eq!(w.record(&first)["created"], false);
    let current = w.ok(&["receipt", "current", "voice-final"]);
    assert_eq!(current, v2);
    assert_eq!(
        w.ok(&["receipt", "show", v1["reference"].as_str().unwrap()]),
        v1
    );
    let mut stale = next.clone();
    stale["result"] = json!("14/15");
    assert_eq!(
        w.error(&["receipt", "record", "--json", &stale.to_string()])["code"],
        "receipt_head_conflict"
    );
    let old = w.ok(&["receipt", "search", "C30", "--date", "2026-11-27"]);
    assert_eq!(old["results"][0]["superseded"], true);
    let offline = w.ok(&["receipt", "brief", "C30"]);
    assert_eq!(offline["source"]["status"], "offline");
    assert_eq!(offline["last_verified"]["reference"], v2["reference"]);
    assert_eq!(offline["last_verified_at"], "2026-11-28T01:01:00.000Z");
    assert_eq!(offline["superseded"][0]["reference"], v1["reference"]);
    assert_eq!(offline["pending_count"], 0);
    let failed = w.ok(&[
        "receipt",
        "brief",
        "--id",
        "voice-final",
        "--repo",
        "Voice",
        "--branch",
        "main",
        "--source-failed",
    ]);
    assert_eq!(failed["source"]["status"], "failed");
    assert_eq!(failed["last_verified_at"], offline["last_verified_at"]);
    let moved = w.ok(&[
        "receipt",
        "brief",
        "C30",
        "--repo",
        "Voice",
        "--branch",
        "main",
        "--observed-sha",
        &"c".repeat(40),
    ]);
    assert_eq!(moved["pending"][0]["reason"], "baseline_moved");
    assert_eq!(moved["pending"][0]["owner"], "验收责任人");

    // A new pending version cannot erase the preceding successful check.
    advance(&mut next, &v2);
    next["state"] = json!("pending");
    next["result"] = json!("awaiting-retest");
    let v3 = w.record(&next)["receipt"].clone();
    let brief = w.ok(&["receipt", "brief", "C30", "--short"]);
    assert_eq!(brief["last_verified"]["reference"], v2["reference"]);
    assert_eq!(brief["last_verified"]["superseded"], true);
    assert_eq!(brief["pending"][0]["reference"], v3["reference"]);
}

#[test]
fn fixed_top_three_retrieval_with_similar_issues_symbols_and_entry_points() {
    let w = World::new();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/receipt/retrieval.json")).unwrap();
    let mut expected = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let mut m = data(&format!("case-{i}"));
        m["repo"] = case["repo"].clone();
        m["entry"] = case["entry"].clone();
        m["owner"] = case["owner"].clone();
        m["task"] = json!("audit");
        m["keys"] = json!([case["key"]]);
        let older = w.record(&m);
        advance(&mut m, &older["receipt"]);
        m["state"] = json!("verified");
        m["result"] = json!(if case["key"] == "#9087" {
            "http-403"
        } else {
            "confirmed"
        });
        let version = w.record(&m)["receipt"].clone();
        expected.push(version);
        m["version"] = json!(1);
        m["supersedes"] = json!([]);
        // Same key but later observation at the wrong entry; also a near-key at the right entry.
        for (variant, key, entry, repo) in [
            ("entry", &case["key"], &case["other_entry"], &case["repo"]),
            ("near", &case["near"], &case["entry"], &case["repo"]),
        ] {
            m["id"] = json!(format!("case-{i}-{variant}"));
            m["keys"] = json!([key]);
            m["entry"] = entry.clone();
            m["repo"] = repo.clone();
            m["owner"] = json!("other-owner");
            m["at"] = json!("2026-11-27T15:59:59Z");
            // Use a distinct repo for the near-key control when the project name itself matches the term.
            if m["repo"] == case["key"] && variant == "near" {
                m["repo"] = json!("near-repo");
            }
            w.record(&m);
        }
    }
    for (case, version) in cases.iter().zip(expected) {
        let key = case["key"].as_str().unwrap();
        let start = Instant::now();
        let output = w.ok(&[
            "receipt",
            "search",
            key,
            "--repo",
            case["repo"].as_str().unwrap(),
            "--entry",
            case["entry"].as_str().unwrap(),
            "--branch",
            "main",
            "--sha",
            &"a".repeat(40),
            "--environment",
            "TEST",
            "--date",
            "2026-11-27",
            "--kind",
            "acceptance",
        ]);
        let hits = output["results"].as_array().unwrap();
        assert_eq!(hits.len(), 2, "{key}: {hits:?}");
        assert_eq!(hits[1]["superseded"], true);
        assert_eq!(hits[0]["reference"], version["reference"]);
        assert_eq!(hits[0]["owner"], case["owner"]);
        eprintln!(
            "{}",
            json!({"corpus":"receipt-v1","key":key,"top3_hit":true,"rank":1,
            "reference":version["reference"],"query_us":output["elapsed_us"],"cli_us":start.elapsed().as_micros() as u64})
        );
    }
    let login = w.ok(&["receipt", "search", "#9087", "--entry", "login"]);
    let business = w.ok(&["receipt", "search", "#9087", "--entry", "business-api"]);
    assert_eq!(login["results"][0]["result"], "http-403");
    assert_eq!(business["results"][0]["result"], "http-403");
    assert_ne!(
        login["results"][0]["reference"],
        business["results"][0]["reference"]
    );
    for (flag, value) in [
        ("--owner", "other-team"),
        ("--owner-file", "other/owner.json"),
        ("--branch", "publish"),
        ("--sha", &"b".repeat(40)),
        ("--env", "PROD"),
        ("--kind", "deployment"),
        ("--since", "2026-11-28"),
        ("--until", "2026-11-26"),
    ] {
        assert_eq!(
            w.ok(&["receipt", "search", "--id", "case-0", flag, value])["results"],
            json!([])
        );
    }
}

#[test]
fn private_body_stays_out_of_search_and_byte_bounded_handoff() {
    let w = World::new();
    let marker = "SYNTHETIC-UNAPPROVED-BODY";
    let owner = w.project.join(".ops/private.json");
    fs::create_dir(owner.parent().unwrap()).unwrap();
    fs::write(&owner, marker).unwrap();
    for i in 0..12 {
        let mut m = data(&format!("private-{i}"));
        m["owner_file"] = json!(".ops/private.json");
        m["owner"] = json!("负责人".repeat(12));
        w.record(&m);
    }
    let mut bad = data("bad");
    bad["excerpt"] = json!(marker);
    let err = w.error(&["receipt", "record", "--json", &bad.to_string()]);
    assert_eq!(err["code"], "invalid_receipt");
    assert!(!err.to_string().contains(marker));
    assert_eq!(
        w.error(&["receipt", "record", "--json", "@.ops/private.json"])["code"],
        "invalid_receipt"
    );
    assert_eq!(w.ok(&["receipt", "search", marker])["results"], json!([]));
    let out = w.run(&["receipt", "brief", "C30", "--short"]);
    assert!(out.stdout.len() < 2000);
    assert!(!std::str::from_utf8(&out.stdout).unwrap().contains(marker));
    let summary = parsed(out);
    assert_eq!(summary["pending_count"], 12);
    assert!((1..12).contains(&summary["pending"].as_array().unwrap().len()));
    // Recorded metadata is a complete, portable Memory object. Restore it in a different store.
    let archive = w.root.path().join("receipts.lwc.zst");
    let archive = archive.to_str().unwrap();
    w.ok(&["compress", archive]);
    let restored = w.root.path().join("restored");
    fs::create_dir(&restored).unwrap();
    parsed(w.run_in(&restored, &["decompress", archive]));
    let reference = summary["pending"][0]["reference"].as_str().unwrap();
    assert!(
        !w.ok(&["memory", "show", reference])
            .to_string()
            .contains(marker)
    );
    assert_eq!(
        parsed(w.run_in(&restored, &["receipt", "show", reference]))["reference"],
        reference
    );
}

#[test]
fn real_git_observation_distinguishes_matching_moved_and_unavailable_branch() {
    let w = World::new();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&w.project)
            .env("HOME", &w.home)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-b", "main"]);
    git(&["commit", "--allow-empty", "-m", "first"]);
    git(&["remote", "add", "evidence", "."]);
    let mut m = data("git-tip");
    m["sha"] = json!(git(&["rev-parse", "HEAD"]));
    m["state"] = json!("verified");
    w.record(&m);
    let args = [
        "receipt",
        "brief",
        "--repo",
        "Voice",
        "--branch",
        "main",
        "--git-remote",
        "evidence",
    ];
    let same = w.ok(&args);
    assert_eq!(same["source"]["sha"], m["sha"]);
    assert_eq!(same["pending_count"], 0);
    git(&["commit", "--allow-empty", "-m", "move"]);
    let moved = w.ok(&args);
    assert_eq!(moved["source"]["status"], "live");
    assert_eq!(moved["pending"][0]["reason"], "baseline_moved");
    git(&["remote", "remove", "evidence"]);
    let failed = w.ok(&args);
    assert_eq!(failed["source"]["status"], "failed");
    assert_eq!(failed["last_verified_at"], same["last_verified_at"]);
    assert_eq!(failed["pending"][0]["reason"], "source_failed");
}

#[test]
fn concurrent_successors_cannot_both_replace_the_same_parent() {
    let w = World::new();
    let mut next = data("two-writers");
    let first = w.record(&next);
    advance(&mut next, &first["receipt"]);
    let barrier = std::sync::Barrier::new(2);
    let outputs = std::thread::scope(|s| {
        let worker = |code: &str| {
            let mut m = next.clone();
            m["result"] = json!(code);
            barrier.wait();
            w.run(&["receipt", "record", "--json", &m.to_string()])
        };
        let one = s.spawn(move || worker("outcome-a"));
        let two = worker("outcome-b");
        [one.join().unwrap(), two]
    });
    assert_eq!(outputs.iter().filter(|o| o.status.success()).count(), 1);
    let rejected = outputs.iter().find(|o| !o.status.success()).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&rejected.stderr).unwrap()["error"]["code"],
        "receipt_head_conflict"
    );
    assert_eq!(w.ok(&["receipt", "current", "two-writers"])["version"], 2);
}

#[test]
fn offline_forks_remain_addressable_until_all_heads_are_reconciled() {
    let w = World::new();
    let original = data("same-stream");
    let v1 = w.record(&original)["receipt"].clone();
    let archive = w.root.path().join("base.lwc.zst");
    w.ok(&["compress", archive.to_str().unwrap()]);
    let other = w.root.path().join("offline-copy");
    fs::create_dir(&other).unwrap();
    parsed(w.run_in(&other, &["decompress", archive.to_str().unwrap()]));
    let mut edit = original.clone();
    advance(&mut edit, &v1);
    edit["result"] = json!("first-observer");
    let one = w.record(&edit)["receipt"].clone();
    edit["result"] = json!("second-observer");
    let two =
        parsed(w.run_in(&other, &["receipt", "record", "--json", &edit.to_string()]))["receipt"]
            .clone();
    let incoming = w.root.path().join("incoming.lwc.zst");
    parsed(w.run_in(&other, &["compress", incoming.to_str().unwrap()]));
    assert_eq!(
        w.ok(&["merge", incoming.to_str().unwrap()])["committed"],
        true
    );
    let err = w.error(&["receipt", "current", "same-stream"]);
    assert_eq!(err["code"], "receipt_head_conflict");
    assert_eq!(err["details"]["heads"].as_array().unwrap().len(), 2);
    let fork = w.ok(&["receipt", "brief", "--id", "same-stream"]);
    assert_eq!(fork["pending_count"], 2);
    assert!(
        fork["pending"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["reason"] == "conflicting_heads")
    );
    edit["version"] = json!(3);
    edit["supersedes"] = json!([two["reference"], one["reference"]]);
    edit["result"] = json!("15/15");
    edit["state"] = json!("verified");
    let reconciled = w.record(&edit)["receipt"].clone();
    assert_eq!(w.ok(&["receipt", "current", "same-stream"]), reconciled);
    for prior in [&v1, &one, &two] {
        assert_eq!(
            w.ok(&["receipt", "show", prior["reference"].as_str().unwrap()]),
            *prior
        );
    }
}
