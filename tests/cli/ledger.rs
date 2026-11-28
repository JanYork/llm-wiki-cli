use super::TestWorld;
use serde_json::{Value, json};

// Each call launches a fresh CLI process against the same bounded project.
fn run(w: &TestWorld, args: &[&str], success: bool) -> Value {
    let out = w.command_in_project_root(&w.project, &w.project, args);
    assert_eq!(
        out.status.success(),
        success,
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(if success { &out.stdout } else { &out.stderr }).unwrap()
}

fn world() -> TestWorld {
    let w = TestWorld::new();
    run(&w, &["init"], true);
    w
}

fn event(pos: i64, source: &str, fact: Value) -> Value {
    json!({"event_id":format!("msg-{pos}"),"issue_id":"C30","stream":"controller-B",
           "after":pos-1,"position":pos,"at":format!("2026-01-01T00:00:{pos:02}Z"),
           "source":source,"source_ref":format!("{source}/message-{pos}"),"fact":fact})
}

fn opened() -> Value {
    event(
        1,
        "controller",
        json!({"kind":"opened","owner":"worker","report_to":"B"}),
    )
}

fn apply(w: &TestWorld, event: &Value, success: bool) -> Value {
    run(
        w,
        &["ledger", "apply", "--json", &event.to_string()],
        success,
    )
}

fn show(w: &TestWorld) -> Value {
    run(
        w,
        &["ledger", "show", "C30", "--at", "2026-01-02T00:00:00Z"],
        true,
    )
}

#[test]
fn ledger_reconnect_after_execution_replays_one_order_and_preserves_both_cursors() {
    let w = world();
    let order = opened();
    let queued = event(2, "t3", json!({"kind":"queued"}));
    let mut delivered = event(3, "t3", json!({"kind":"delivered"}));
    delivered["position"] = json!(21052);
    let mut taken = event(4, "recipient", json!({"kind":"taken","actor":"worker"}));
    taken["stream"] = json!("recipient");
    taken["after"] = json!(0);
    taken["position"] = json!(1);
    apply(&w, &order, true);
    run(&w, &["ledger", "observe", "controller-B", "21154"], true);
    apply(&w, &queued, true);
    assert_eq!(show(&w)["stage"], "queued");
    let mut fake = taken.clone();
    fake["source"] = json!("t3");
    assert_eq!(
        apply(&w, &fake, false)["error"]["code"],
        "invalid_ledger_event"
    );
    let mut skipped = delivered.clone();
    skipped["after"] = json!(10);
    assert_eq!(
        apply(&w, &skipped, false)["error"]["code"],
        "ledger_cursor_conflict"
    );
    apply(&w, &taken, true);
    assert_eq!(show(&w)["stage"], "taken");
    let mut executed = event(5, "recipient", json!({"kind":"executed","actor":"worker"}));
    executed["stream"] = json!("recipient");
    executed["after"] = json!(1);
    executed["position"] = json!(2);
    apply(&w, &executed, true); // The worker commits while the controller is offline.
    apply(&w, &delivered, true); // A late transport receipt cannot demote the order.

    for message in [&order, &queued, &delivered, &taken, &executed] {
        assert_eq!(apply(&w, message, true)["created"], false);
    }
    let snapshot = show(&w);
    assert_eq!(snapshot["stage"], "executed");
    assert_eq!(snapshot["events"].as_array().unwrap().len(), 5);
    assert_eq!(run(&w, &["ledger", "list"], true)["issues"], json!(["C30"]));
    let mut changed = taken.clone();
    changed["source_ref"] = json!("another-ack");
    assert_eq!(
        apply(&w, &changed, false)["error"]["code"],
        "ledger_event_conflict"
    );
    let mut duplicate = event(6, "controller", order["fact"].clone());
    duplicate["after"] = json!(21052);
    duplicate["position"] = json!(21053);
    assert_eq!(
        apply(&w, &duplicate, false)["error"]["code"],
        "ledger_issue_exists"
    );
    duplicate["issue_id"] = json!("C31");
    duplicate["event_id"] = taken["event_id"].clone();
    assert_eq!(
        apply(&w, &duplicate, false)["error"]["code"],
        "ledger_event_conflict"
    );
    let cursor = run(&w, &["ledger", "cursor", "controller-B"], true);
    assert_eq!(cursor["persisted_cursor"], 21052);
    assert_eq!(cursor["read_cursor"], 21154);
    assert_eq!(
        run(&w, &["ledger", "cursor", "recipient"], true)["persisted_cursor"],
        2
    );
}

#[test]
fn ledger_assignment_has_one_recipient_at_each_effective_time() {
    let w = world();
    apply(&w, &opened(), true);
    let reassigned = event(
        2,
        "controller",
        json!({"kind":"reassigned","owner":"ops","report_to":"A"}),
    );
    apply(&w, &reassigned, true);
    let earlier = run(
        &w,
        &["ledger", "show", "C30", "--at", "2026-01-01T00:00:01Z"],
        true,
    );
    assert_eq!(earlier["assignment"]["owner"], "worker");
    assert_eq!(earlier["assignment"]["report_to"], "B");
    let now = show(&w);
    assert_eq!(now["assignment"]["owner"], "ops");
    assert_eq!(now["assignment"]["report_to"], "A");
    assert_eq!(now["assignment"]["effective_at"], reassigned["at"]);
    apply(
        &w,
        &event(3, "recipient", json!({"kind":"taken","actor":"worker"})),
        false,
    );
    apply(
        &w,
        &event(3, "recipient", json!({"kind":"taken","actor":"ops"})),
        true,
    );
    let mut retro = event(
        4,
        "controller",
        json!({"kind":"reassigned","owner":"other","report_to":"A"}),
    );
    retro["at"] = json!("2026-01-01T00:00:02.500Z");
    apply(&w, &retro, false);
    assert_eq!(show(&w)["events"].as_array().unwrap().len(), 3);
}

fn record_receipt(
    w: &TestWorld,
    kind: &str,
    task: &str,
    state: &str,
    result: &str,
    version: u32,
    previous: &[&str],
) -> String {
    let id = format!("{task}-{kind}-{state}-{result}");
    let data = json!({"id":id,"task":task,"version":version,"owner":"ops","owner_file":".ops/evidence.json",
        "repo":"app","branch":"main","sha":"a".repeat(40),"environment":"test","entry":"client",
        "kind":kind,"at":"2026-01-01T00:00:00Z","state":state,"result":result,"evidence_id":"sample",
        "evidence_sha256":"b".repeat(64),"supersedes":previous});
    run(w, &["receipt", "record", "--json", &data.to_string()], true)["receipt"]["reference"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn ledger_git_deployment_test_and_acceptance_keep_their_own_evidence() {
    let w = world();
    apply(&w, &opened(), true);
    let mut merged = event(
        2,
        "git",
        json!({"kind":"merged","repo":"app","target_ref":"refs/heads/main"}),
    );
    apply(&w, &merged, false);
    merged["source_ref"] = json!("a".repeat(40));
    apply(&w, &merged, true);
    let mut deployed = event(3, "deployment", json!({"kind":"deployed"}));
    let deploy_ref = record_receipt(&w, "deployment", "C30", "verified", "deployed", 1, &[]);
    deployed["receipt_ref"] = json!(deploy_ref);
    apply(&w, &deployed, true);
    let mut tested = event(4, "business_test", json!({"kind":"tested"}));
    tested["receipt_ref"] = deployed["receipt_ref"].clone();
    apply(&w, &tested, false);
    tested["receipt_ref"] = json!(record_receipt(
        &w,
        "business_test",
        "C30",
        "verified",
        "failed",
        1,
        &[]
    ));
    apply(&w, &tested, true);
    assert_eq!(show(&w)["stage"], "opened");

    let mut accepted = event(5, "acceptance", json!({"kind":"accepted"}));
    for reference in [
        record_receipt(&w, "acceptance", "C30", "verified", "14/15", 1, &[]),
        format!("receipt:sha256:{}", "0".repeat(64)),
        record_receipt(&w, "acceptance", "C31", "verified", "15/15", 1, &[]),
        record_receipt(&w, "acceptance", "C30", "pending", "15/15", 1, &[]),
    ] {
        accepted["receipt_ref"] = json!(reference);
        apply(&w, &accepted, false);
    }
    let reference = record_receipt(&w, "acceptance", "C30", "verified", "15/15", 1, &[]);
    accepted["receipt_ref"] = json!(reference);
    apply(&w, &accepted, true);
    record_receipt(
        &w,
        "acceptance",
        "C30",
        "verified",
        "15/15",
        2,
        &[&reference],
    );
    assert_eq!(apply(&w, &accepted, true)["created"], false);
    let snapshot = show(&w);
    assert_eq!(snapshot["stage"], "accepted");
    assert_eq!(snapshot["events"][4]["receipt_ref"], reference);
    assert!(!snapshot.to_string().contains(".ops/"));
}

#[test]
fn ledger_rejected_writes_leave_the_workspace_and_cursor_unchanged() {
    let w = world();
    let outside = w.home.join("event.json");
    std::fs::write(&outside, opened().to_string()).unwrap();
    let refused = run(
        &w,
        &[
            "ledger",
            "apply",
            "--json",
            &format!("@{}", outside.display()),
        ],
        false,
    );
    assert_eq!(refused["error"]["code"], "project_root_escape");
    run(
        &w,
        &[
            "--scope",
            "global",
            "ledger",
            "apply",
            "--json",
            &opened().to_string(),
        ],
        false,
    );
    run(
        &w,
        &[
            "--changeset",
            "draft",
            "ledger",
            "apply",
            "--json",
            &opened().to_string(),
        ],
        false,
    );
    run(&w, &["config", "set", "--memory", "disabled"], true);
    assert_eq!(
        apply(&w, &opened(), false)["error"]["code"],
        "memory_disabled"
    );
    run(&w, &["config", "set", "--memory", "enabled"], true);
    assert_eq!(
        run(&w, &["ledger", "cursor", "controller-B"], true)["persisted_cursor"],
        0
    );
    assert_eq!(run(&w, &["ledger", "list"], true)["issues"], json!([]));
}

#[test]
fn ledger_concurrent_delivery_returns_one_created_receipt() {
    let w = world();
    let created = std::thread::scope(|scope| {
        let first = scope.spawn(|| apply(&w, &opened(), true));
        let second = scope.spawn(|| apply(&w, &opened(), true));
        [first.join().unwrap(), second.join().unwrap()]
            .into_iter()
            .filter(|r| r["created"] == true)
            .count()
    });
    assert_eq!(created, 1);
    assert_eq!(show(&w)["events"].as_array().unwrap().len(), 1);
}
