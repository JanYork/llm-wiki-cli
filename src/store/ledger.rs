use super::{
    MemoryChangeInput, MemoryEventInput, MemoryEvidenceInput, Store, hash_content,
    insert_memory_record, memory_fingerprint, memory_logical_bytes,
};
use crate::error::{AppError, Result};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const FACT: &str = "lwc.ledger.fact.v1";
const READ: &str = "lwc.ledger.read.v1";
const PREFIX: &str = "lwc.ledger.v1/";

pub(super) fn reserved_memory(input: &MemoryEventInput) -> bool {
    matches!(input.event_type.as_str(), FACT | READ)
        || input
            .request_id
            .as_deref()
            .is_some_and(|s| s.starts_with(PREFIX))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Event {
    event_id: String,
    issue_id: String,
    stream: String,
    after: i64,
    position: i64,
    at: DateTime<Utc>,
    source: Source,
    source_ref: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    receipt_ref: Option<String>,
    fact: Fact,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    Controller,
    T3,
    Recipient,
    Git,
    Deployment,
    BusinessTest,
    Acceptance,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Fact {
    Opened { owner: String, report_to: String },
    Reassigned { owner: String, report_to: String },
    Queued {},
    Delivered {},
    Taken { actor: String },
    Executed { actor: String },
    Merged { repo: String, target_ref: String },
    Deployed {},
    Tested {},
    Accepted {},
}

impl Fact {
    fn routing(&self) -> Option<(&str, &str)> {
        match self {
            Self::Opened { owner, report_to } | Self::Reassigned { owner, report_to } => {
                Some((owner, report_to))
            }
            _ => None,
        }
    }

    fn authority(&self) -> Source {
        match self {
            Self::Opened { .. } | Self::Reassigned { .. } => Source::Controller,
            Self::Queued {} | Self::Delivered {} => Source::T3,
            Self::Taken { .. } | Self::Executed { .. } => Source::Recipient,
            Self::Merged { .. } => Source::Git,
            Self::Deployed {} => Source::Deployment,
            Self::Tested {} => Source::BusinessTest,
            Self::Accepted {} => Source::Acceptance,
        }
    }
}

fn invalid(message: &str) -> AppError {
    AppError::new("invalid_ledger_event", message)
}

fn confirms_outcome(kind: &str, result: &str) -> bool {
    let result = result.to_ascii_lowercase();
    match result.as_str() {
        "passed" | "pass" | "success" | "succeeded" => true,
        "accepted" => kind == "acceptance",
        "deployed" => kind == "deployment",
        ratio if kind == "acceptance" => ratio.split_once('/').is_some_and(|(passed, total)| {
            passed == total && total.parse::<u64>().is_ok_and(|n| n > 0)
        }),
        _ => false,
    }
}

fn identifier(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 512
        || !value
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.:/#@+".contains(c))
    {
        return Err(invalid("expected a bounded identifier without whitespace"));
    }
    if !crate::secret_scan::detect_possible_secret_reasons(
        std::path::Path::new("ledger.json"),
        value,
    )
    .is_empty()
    {
        return Err(invalid("possible credential in event metadata"));
    }
    Ok(())
}

impl Event {
    fn validate(&self) -> Result<()> {
        for value in [
            &self.event_id,
            &self.issue_id,
            &self.stream,
            &self.source_ref,
        ] {
            identifier(value)?;
        }
        if self.after < 0 || self.position <= self.after {
            return Err(invalid("position must follow a nonnegative predecessor"));
        }
        if self.source != self.fact.authority() {
            return Err(invalid("source does not attest this kind of fact"));
        }
        if let Some((owner, report_to)) = self.fact.routing() {
            identifier(owner)?;
            identifier(report_to)?;
        }
        if let Fact::Taken { actor } | Fact::Executed { actor } = &self.fact {
            identifier(actor)?;
        }
        if matches!(
            self.fact,
            Fact::Deployed {} | Fact::Tested {} | Fact::Accepted {}
        ) && self.receipt_ref.is_none()
        {
            return Err(invalid(
                "deployment, business test and acceptance require a versioned receipt reference",
            ));
        }
        if let Fact::Merged { repo, target_ref } = &self.fact {
            identifier(repo)?;
            identifier(target_ref)?;
        }
        if matches!(self.fact, Fact::Merged { .. })
            && !(matches!(self.source_ref.len(), 40 | 64)
                && self.source_ref.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(invalid(
                "merged requires the full Git commit ID as source_ref",
            ));
        }
        Ok(())
    }
}

// A pinned Memory record is the journal entry. Its stream position and fact share
// the same transaction, replica policy, archive and recovery path.
fn capsule(
    kind: &str,
    key: String,
    context: &str,
    observed: String,
    stream: &str,
    position: i64,
) -> MemoryEventInput {
    MemoryEventInput {
        request_id: Some(format!("{PREFIX}{key}")),
        event_type: kind.to_owned(),
        context: context.to_owned(),
        occurred_at: None,
        valid_from: None,
        valid_to: None,
        pinned: true,
        observed: vec![observed],
        decision: vec![],
        constraints: vec![],
        learned: vec![],
        unresolved: vec![],
        outcome: vec![],
        changes: vec![MemoryChangeInput {
            subject: stream.to_owned(),
            before: None,
            after: Some(position.to_string()),
            reason: None,
        }],
        evidence: vec![],
        relations: vec![],
    }
}

fn positions(conn: &Connection, stream: &str) -> Result<(i64, i64)> {
    let (read, persisted, forked) = conn.query_row(
        "SELECT COALESCE(MAX(CAST(c.after_value AS INTEGER)),0),
                COALESCE(MAX(CASE WHEN e.event_type=?2 THEN CAST(c.after_value AS INTEGER) END),0),
                COUNT(CASE WHEN e.event_type=?2 THEN 1 END) >
                COUNT(DISTINCT CASE WHEN e.event_type=?2 THEN c.before_value END)
         FROM memory_events e JOIN memory_changes c ON c.event_id=e.id AND c.ordinal=0
         WHERE e.event_type IN (?2,?3) AND c.subject=?1",
        params![stream, FACT, READ],
        |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, bool>(2)?)),
    )?;
    if forked {
        return Err(AppError::new(
            "ledger_cursor_conflict",
            "stream has competing successors; reconcile its writers",
        ));
    }
    Ok((read, persisted))
}

fn issue_events(conn: &Connection, issue: &str) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare(
        "SELECT f.value FROM memory_events e JOIN memory_fragments f
         ON f.event_id=e.id AND f.kind='observed' AND f.ordinal=0
         WHERE e.event_type=?1 AND e.context=?2",
    )?;
    let mut events: Vec<Event> = Vec::new();
    for row in stmt.query_map(params![FACT, issue], |r| r.get::<_, String>(0))? {
        events
            .push(serde_json::from_str(&row?).map_err(|_| invalid("invalid stored ledger fact"))?);
    }
    events.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.event_id.cmp(&b.event_id)));
    Ok(events)
}

fn route_at<'a>(events: &'a [Event], at: &DateTime<Utc>) -> Option<&'a Event> {
    events
        .iter()
        .rev()
        .find(|event| event.at <= *at && event.fact.routing().is_some())
}

fn check_append(conn: &Connection, event: &Event) -> Result<()> {
    let (_, persisted) = positions(conn, &event.stream)?;
    if persisted != event.after {
        return Err(AppError::new(
            "ledger_cursor_conflict",
            "resume from the persisted position",
        )
        .with_details(json!({"stream":event.stream,"persisted_cursor":persisted})));
    }
    let events = issue_events(conn, &event.issue_id)?;
    if matches!(event.fact, Fact::Opened { .. }) {
        if !events.is_empty() {
            return Err(AppError::new(
                "ledger_issue_exists",
                "work order already exists",
            ));
        }
        return Ok(());
    }
    let route = route_at(&events, &event.at)
        .ok_or_else(|| invalid("work order has no effective assignment at this time"))?;
    if let Fact::Taken { actor } | Fact::Executed { actor } = &event.fact
        && route.fact.routing().map(|(owner, _)| owner) != Some(actor.as_str())
    {
        return Err(invalid("recipient fact must identify the effective owner"));
    }
    if let Some((owner, _)) = event.fact.routing() {
        if route.at == event.at {
            return Err(invalid(
                "two assignments cannot take effect at the same instant",
            ));
        }
        let until = events
            .iter()
            .find(|e| e.at > event.at && e.fact.routing().is_some());
        if events.iter().any(|e| {
            e.at >= event.at
                && until.is_none_or(|next| e.at < next.at)
                && matches!(&e.fact, Fact::Taken { actor } | Fact::Executed { actor } if actor != owner)
        }) {
            return Err(invalid("assignment would contradict an existing recipient fact"));
        }
    }
    Ok(())
}

impl Store {
    // Keep the policy-guarded insert, predecessor check and reference resolution
    // on one connection with a reserved SQLite writer. Replays are read-only.
    fn persist_ledger(
        &self,
        max_bytes: u64,
        record_key: &str,
        input: MemoryEventInput,
        check: impl FnOnce(&Store) -> Result<()>,
    ) -> Result<bool> {
        let key = input
            .request_id
            .as_deref()
            .expect("capsule always sets request_id");
        let fingerprint = memory_fingerprint(&input)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let previous = tx
            .query_row(
                "SELECT fingerprint FROM memory_events WHERE request_id=?1",
                [key],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        if let Some(previous) = previous {
            if previous != fingerprint {
                return Err(AppError::new(
                    "ledger_event_conflict",
                    "event ID already has a different payload",
                ));
            }
            tx.commit()?;
            return Ok(false);
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM meta WHERE key='changeset_frozen')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(AppError::new(
                "changeset_frozen",
                "store is frozen for publication",
            ));
        }
        check(self)?;
        let bytes = memory_logical_bytes(&input)?;
        let used = super::memory_logical_bytes_state(&tx)?;
        if used.saturating_add(bytes as u64) > max_bytes {
            return Err(AppError::new(
                "ledger_capacity",
                "insufficient Memory capacity for this pinned event",
            ));
        }
        // A fact replayed independently on two replicas must produce the same
        // portable record. The operation log carries the local ingestion time.
        let timestamp = input
            .occurred_at
            .clone()
            .unwrap_or_else(|| Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        insert_memory_record(
            &tx,
            &input,
            &hash_content(record_key),
            &timestamp,
            &timestamp,
            &fingerprint,
            bytes,
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub(crate) fn ledger_apply(&mut self, event: Event, max_bytes: u64) -> Result<Value> {
        event.validate()?;
        let payload = serde_json::to_string(&event).map_err(|e| invalid(&e.to_string()))?;
        let mut input = capsule(
            FACT,
            format!("event/{}", event.event_id),
            &event.issue_id,
            payload,
            &event.stream,
            event.position,
        );
        input.changes[0].before = Some(event.after.to_string());
        input.occurred_at = Some(event.at.to_rfc3339());
        if let Some(reference) = &event.receipt_ref {
            input.evidence.push(MemoryEvidenceInput {
                reference: reference.clone(),
                excerpt: None,
            });
        }
        let record_key = if matches!(event.fact, Fact::Opened { .. }) {
            format!("{PREFIX}issue/{}", event.issue_id)
        } else {
            format!("{PREFIX}event/{}", event.event_id)
        };
        let created = self.persist_ledger(max_bytes, &record_key, input, |store| {
            if let Some(reference) = &event.receipt_ref {
                let receipt = store.resolve_receipt(reference)?;
                if receipt.metadata.task != event.issue_id {
                    return Err(invalid("receipt belongs to a different work order"));
                }
                let expected = match event.fact {
                    Fact::Deployed {} => Some("deployment"),
                    Fact::Tested {} => Some("business_test"),
                    Fact::Accepted {} => Some("acceptance"),
                    _ => None,
                };
                if let Some(kind) = expected
                    && (receipt.metadata.kind != kind
                        || receipt.metadata.state != super::receipt::State::Verified)
                {
                    return Err(invalid(
                        "fact requires a verified receipt of the corresponding kind",
                    ));
                }
                if let Some(kind) = expected {
                    let verified_at = receipt
                        .metadata
                        .at
                        .parse::<DateTime<Utc>>()
                        .map_err(|_| invalid("receipt has an invalid verification time"))?;
                    if verified_at > event.at {
                        return Err(invalid("fact predates its verification receipt"));
                    }
                    if kind != "business_test" && !confirms_outcome(kind, &receipt.metadata.result)
                    {
                        return Err(invalid("receipt result does not confirm this outcome"));
                    }
                }
            }
            check_append(&store.conn, &event)
        })?;
        Ok(
            json!({"issue_id":event.issue_id,"event_id":event.event_id,"created":created,
            "stream":event.stream,"committed_position":event.position}),
        )
    }

    pub(crate) fn ledger_observe(
        &mut self,
        stream: &str,
        position: i64,
        max_bytes: u64,
    ) -> Result<Value> {
        identifier(stream)?;
        if position < 0 {
            return Err(invalid("read position must be nonnegative"));
        }
        let input = capsule(
            READ,
            format!("read/{stream}/{position}"),
            stream,
            position.to_string(),
            stream,
            position,
        );
        self.persist_ledger(
            max_bytes,
            &format!("{PREFIX}read/{stream}/{position}"),
            input,
            |_| Ok(()),
        )?;
        self.ledger_cursor(stream)
    }

    pub(crate) fn ledger_cursor(&self, stream: &str) -> Result<Value> {
        identifier(stream)?;
        let (read, persisted) = positions(&self.conn, stream)?;
        Ok(json!({"stream":stream,"read_cursor":read,"persisted_cursor":persisted}))
    }

    pub(crate) fn ledger_list(&self, limit: usize, offset: usize) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT context FROM memory_events WHERE event_type=?1 ORDER BY context LIMIT ?2 OFFSET ?3")?;
        let ids = stmt
            .query_map(
                params![
                    FACT,
                    i64::try_from(limit).unwrap_or(i64::MAX),
                    i64::try_from(offset).unwrap_or(i64::MAX)
                ],
                |r| r.get::<_, String>(0),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"issues":ids}))
    }

    pub(crate) fn ledger_show(&self, issue: &str, at: DateTime<Utc>) -> Result<Value> {
        let events = issue_events(&self.conn, issue)?;
        if events.is_empty() {
            return Err(AppError::new(
                "ledger_issue_missing",
                "work order not found",
            ));
        }
        let effective = route_at(&events, &at).map(|event| {
            let (owner, report_to) = event
                .fact
                .routing()
                .expect("route_at selects an assignment");
            let acknowledgement = events.iter().rev().find(|fact| {
                fact.at >= event.at && fact.at <= at
                    && matches!(&fact.fact, Fact::Taken { actor } | Fact::Executed { actor } if actor == owner)
            });
            json!({"owner":owner,"report_to":report_to,"effective_at":event.at,
                "recipient_event_id":acknowledgement.map(|fact| &fact.event_id)})
        });
        let stages = [
            "opened",
            "queued",
            "delivered",
            "taken",
            "executed",
            "accepted",
        ];
        let stage = events
            .iter()
            .filter(|e| e.at <= at)
            .filter_map(|e| match e.fact {
                Fact::Opened { .. } => Some(0),
                Fact::Queued {} => Some(1),
                Fact::Delivered {} => Some(2),
                Fact::Taken { .. } => Some(3),
                Fact::Executed { .. } => Some(4),
                Fact::Accepted {} => Some(5),
                _ => None,
            })
            .max()
            .map(|i| stages[i]);
        Ok(
            json!({"issue_id":issue,"as_of":at,"assignment":effective,"stage":stage,"events":events}),
        )
    }
}
