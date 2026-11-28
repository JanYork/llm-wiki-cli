#[test]
fn storage_samples_files_and_work_without_opening_databases() {
    let world = TestWorld::new();
    world.write(".lwc/wiki.db", "opaque");
    let wal = world.write(".lwc/wiki.db-wal", "wal");
    world.write(".lwc/codegraph/codegraph.db", "index");
    world.write(".lwc/codegraph/daemon.log", "log");
    world.write(".lwc/checkpoints/one.db", "checkpoint");
    world.write(".lwc/work/a/state.json", r#"{"state":"succeeded"}"#);
    world.write(".lwc/work/b/state.json", r#"{"state":"running"}"#);
    world.write(".lwc/work/c/state.json", "broken");
    world.write(".lwc/work/graph-pending.json", "{}");
    let sample = world.ok(&world.project, &["storage"]);
    assert_eq!(sample["layers"]["wiki_wal"]["bytes"], 3);
    assert_eq!(sample["layers"]["codegraph_db"]["bytes"], 5);
    assert_eq!(sample["layers"]["codegraph_other"]["bytes"], 3);
    assert_eq!(sample["layers"]["checkpoints"]["files"], 1);
    assert_eq!(sample["work_state_files"], 3);
    assert_eq!(
        sample["work_states"],
        serde_json::json!({"succeeded":1,"running":1,"unknown":1})
    );
    assert!(sample["sqlite"]["wiki_watermark"].is_null());
    let baseline = world.write("sample.json", &sample.to_string());
    let args = ["storage", "--since", as_str(&baseline)];
    let again = world.ok(&world.project, &args);
    assert_eq!(again["layers"], sample["layers"]);
    assert_eq!(again["comparison"]["delta_bytes"]["wiki_wal"], 0);
    assert_eq!(fs::read(&wal).unwrap(), b"wal");
    fs::write(&wal, b"wal grows").unwrap();
    assert_eq!(
        world.ok(&world.project, &args)["comparison"]["delta_bytes"]["wiki_wal"],
        6
    );
    let other = TestWorld::new();
    assert_eq!(
        other.err(&other.project, &args)["error"]["code"],
        "storage_baseline_mismatch"
    );
    assert!(!other.project.join(".lwc").exists());
}

#[test]
fn storage_observes_a_live_wal_without_advancing_its_checkpoint() {
    let world = TestWorld::new();
    fs::create_dir(world.project.join(".lwc")).unwrap();
    let db = Connection::open(world.project.join(".lwc/wiki.db")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE fact(id);",
    )
    .unwrap();
    let sample = || world.ok(&world.project, &["storage"])["sqlite"]["wiki_watermark"].clone();
    let before = sample();
    assert!(before["committed_frames"].as_u64().unwrap() > 0);
    assert_eq!(before["backfilled_frames"], 0);
    assert_eq!(sample(), before);
    db.execute_batch("PRAGMA wal_checkpoint(PASSIVE)").unwrap();
    assert_eq!(sample()["backfilled_frames"], before["committed_frames"]);
}
