# Versioned evidence receipts

A receipt identifies one fact stream, for example the C30 natural-sample acceptance. The owner of the evidence supplies a small envelope of metadata approved for the selected store. People with access to the store can read **all** submitted fields through the receipt and Memory interfaces. Keep private bytes, excerpts, sensitive paths and credentials at their original access boundary. Use an approved relative owner-file name or alias and an opaque evidence ID. The CLI accepts inline JSON or stdin. It never opens owner files or evidence IDs, and does not compute or attest the supplied evidence digest.

## Record and reference a version

Run in an initialized project with Memory enabled. This example uses synthetic identifiers and digests.

```sh
lwc receipt record --json - <<'JSON'
{
  "id":"voice-final", "version":1, "task":"C30",
  "owner":"voice-owner", "owner_file":"owners/voice.json",
  "repo":"Voice", "branch":"main", "sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  "environment":"TEST", "entry":"natural-sample", "kind":"acceptance",
  "at":"2026-11-28T09:00:00+08:00", "state":"pending", "result":"awaiting-sample",
  "evidence_id":"ops-42", "evidence_sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  "keys":["VoiceCheck"], "supersedes":[]
}
JSON
lwc receipt current voice-final
```

For the 15/15 verification submit the same stream ID, version 2, the verified timestamp, state `verified`, result `15/15`, updated evidence ID and digest, and `supersedes` containing the **complete** reference returned for version 1. Record a pending retest as a new version. An exact retry returns the original reference with `created=false`. A competing successor in the same store receives `receipt_head_conflict` with the actual heads.

Use `receipt current <id>` to resolve a moving stream. Cite the returned `receipt:sha256:<64 lowercase hex>` from Wiki, PRs, threads, C1 or C2 and use `receipt show <reference>` in the same store or a synchronized copy. Rust callers with a selected Store can use `Store::resolve_receipt`. Every resolution verifies the metadata digest. The hashed bytes are the UTF-8 type name `lwc.receipt.v1`, one NUL byte and the compact serialized v1 Metadata struct in declaration order. Timestamps use UTC milliseconds. Keys and parent references are sorted and deduplicated. A reference preserves the submitted metadata, including the owner, commit, source timestamp and declared evidence digest.

## Scoped retrieval and handoff

```sh
lwc receipt search C30 --repo Voice --branch main --env TEST --entry natural-sample --type acceptance
lwc receipt search VoiceCheck --owner voice-owner --date 2026-11-28
lwc receipt search '#9087' --entry login
lwc receipt search '#9087' --entry business-api
lwc receipt brief --task C30 --short
lwc receipt brief --id voice-final --repo Voice --branch main --git-remote origin
```

Search combines exact, case-sensitive identifiers with all supplied filters. The positional key matches the stream, task, repo, entry, evidence ID or an explicit key (use keys for issue numbers, PRs and exact symbols). `--sha` selects a full Git object ID. `--since` and `--until` use inclusive UTC calendar dates. Current versions rank first, then newer observation time, higher version and stable reference. Filtering out a successor preserves the predecessor's superseded status. Search defaults to three results and supports `--offset` and `--limit`.

The handoff reports the last verified fact in scope, its time, superseded facts, and pending or conflicting heads with their owners. A verified result can be a failure such as `http-403`. The entry distinguishes login from the business API. Default reads are offline. For an opt-in live check, run in the checkout corresponding to the supplied repo label and use a named Git remote. The CLI reads the exact remote branch tip with `git ls-remote`. A changed tip requires review, a failed check preserves the last verification. A caller with an external observation can instead pass `--observed-sha <SHA>` or `--source-failed` with the exact repo and branch. A matching tip checks the revision only. The business verification timestamp always comes from its recorded version.

Short mode emits one UTF-8 JSON line under 2,000 bytes, including its newline. Counts cover all matching records. Whole references and owner identifiers survive truncation. Use the full brief or paged search to retrieve omitted rows.

## Storage and compatibility

Each version is a pinned core Memory object keyed by its content reference. Native supersedes relations preserve replica permission checks for predecessors. Existing Memory schema, normalization, archive and team sync formats carry the metadata. Reads use a read-only connection. Receipt writes use an immediate transaction, enforce the configured Memory capacity and do not trigger eviction. On a legacy schema requiring migration, perform the normal store migration before using read-only receipt commands.

`--space` and project bindings select the same replica as other core commands. Viewer, expired lease and denied writes remain subject to the existing replica policy. Independent offline successors survive sync as distinct objects. Current lookup reports all conflicting heads. Reconcile them with a new version that names every head and advances the maximum version. The original records stay addressable. Access to a receipt grants access to the approved metadata only. External file ACLs, admission of evidence and the repo-to-remote mapping belong to the operator.

## Fixed retrieval baseline

[The fixture](../tests/fixtures/receipt/retrieval.json) pairs six exact queries with near keys and alternate entries. The CLI regression creates a superseded predecessor, the current positive and two later controls per query. For each scoped lookup it emits a JSON line with the actual reference, Top-3 hit, rank, in-process query microseconds and full CLI wall microseconds. Capture the Pro run to establish measured values for that host.

```sh
cargo test --locked --test receipt_cli -- --nocapture
cargo test --locked --test team_cli team_server_bootstrap_and_http_boundaries
```
