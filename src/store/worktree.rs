// Compare exactly the portable event, including feedback and relations.
// Request IDs are local idempotency keys and are omitted by Sync.
fn sync_memory_event_payload(conn: &Connection, id: &str) -> Result<Value> {
    let mut event = load_memory_event(conn, id)?;
    event.as_object_mut().unwrap().remove("request_id");
    let mut feedback = conn.prepare(
        "SELECT signal,reason,created_at FROM memory_feedback
         WHERE event_id=?1 ORDER BY created_at,id",
    )?;
    event["feedback"] = json!(
        feedback
            .query_map([id], |row| Ok(json!({
                "signal": row.get::<_, String>(0)?, "reason": row.get::<_, String>(1)?,
                "created_at": row.get::<_, String>(2)?,
            })))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    );
    Ok(event)
}

pub(crate) fn memory_event_coverage(
    source: Option<&Store>,
    target: Option<&Store>,
    same: bool,
    offset: usize,
    limit: usize,
) -> Result<Value> {
    let target = target.map(|store| &store.conn);
    let target_version = target.map(store_identity).transpose()?;
    let Some(source) = source else {
        return Ok(json!({"status": "source_missing", "target_version": target_version}));
    };
    let source = &source.conn;
    let source_version = store_identity(source)?;
    if same {
        let count: usize =
            source.query_row("SELECT count(*) FROM memory_events", [], |row| row.get(0))?;
        return Ok(
            json!({"status":"complete","source_version":source_version,"target_version":source_version,
            "covered":count,"missing":0,"different":0,"evidence":[],"has_more":false}),
        );
    }

    let mut ids = source.prepare("SELECT id FROM memory_events ORDER BY id")?;
    let mut evidence = Vec::new();
    let (mut covered, mut missing, mut different) = (0usize, 0usize, 0usize);
    for id in ids.query_map([], |row| row.get::<_, String>(0))? {
        let id = id?;
        let target_payload = match target {
            Some(tx) => match sync_memory_event_payload(tx, &id) {
                Ok(event) => Some(event),
                Err(error) if error.code == "memory_event_not_found" => None,
                Err(error) => return Err(error),
            },
            None => None,
        };
        let source_payload = sync_memory_event_payload(source, &id)?;
        let reason = match &target_payload {
            Some(event) if event == &source_payload => {
                covered += 1;
                continue;
            }
            Some(_) => {
                different += 1;
                "different"
            }
            None => {
                missing += 1;
                "missing"
            }
        };
        if missing + different > offset && evidence.len() < limit {
            let digest = |event: &Value| hash_content(&event.to_string());
            let differing_fields = target_payload.as_ref().map(|target| {
                source_payload
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(key, value)| target.get(key.as_str()) != Some(*value))
                    .map(|(key, _)| key)
                    .collect::<Vec<_>>()
            });
            evidence.push(json!({
                "event_id": id, "reason": reason,
                "source_digest": digest(&source_payload),
                "target_digest": target_payload.as_ref().map(digest),
                "differing_fields": differing_fields
            }));
        }
    }
    let status = if target.is_none() {
        "target_missing"
    } else if missing + different > 0 {
        "incomplete"
    } else {
        "complete"
    };
    Ok(json!({
        "status": status, "source_version": source_version, "target_version": target_version,
        "covered": covered, "missing": missing, "different": different,
        "has_more": missing + different > offset.saturating_add(evidence.len()),
        "offset": offset, "evidence": evidence
    }))
}
impl Store {
    pub(crate) fn open_worktree_snapshot(path: &Path) -> Result<Self> {
        let store = Self::open_for_hook("project", path)?;
        store.begin_read_snapshot()?;
        Ok(store)
    }
}
