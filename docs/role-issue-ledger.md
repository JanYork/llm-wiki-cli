# Cross-role issue ledger

`lwc ledger` records work orders in the selected project's existing Memory store. The caller supplies externally observed facts and identifiers approved for that store. The ledger does not contact T3 or Git, dispatch a message, or run the work order.

Create an order once with its stable issue ID, the controller's message ID, the effective owner and the single report recipient.

```sh
lwc ledger apply --json '{"issue_id":"C30","event_id":"B/order-1","stream":"controller-B","after":0,"position":21052,"at":"2026-11-27T10:00:00Z","source":"controller","source_ref":"thread/B/message/21052","fact":{"kind":"opened","owner":"executor","report_to":"B"}}'
lwc ledger observe controller-B 21154
lwc ledger cursor controller-B
lwc ledger show C30 --at 2026-11-27T12:00:00Z
```

Here the read position is 21154 and the last committed position is 21052. Each stream has its own positions. Supply the committed predecessor in `after` and the source's next processed position in `position`. The fact and its position commit in one transaction. A sparse source can jump positions. A stale predecessor fails. Use the original envelope when retrying after a lost response. A matching event ID and payload return `created=false`. Changing the payload under the same ID fails.

The issue's stage reflects the furthest directly reported coordination fact at the requested time. The event history preserves each fact with its source. Reassignment changes the owner and report recipient together at `at`. The effective assignment's `recipient_event_id` identifies its latest takeover or execution acknowledgement. A disconnected controller can use `ledger list`, `ledger show ISSUE` and `ledger cursor STREAM` from a fresh process.

| Fact | Source | Required metadata |
| --- | --- | --- |
| opened, reassigned | controller | Owner and report recipient |
| queued, delivered | t3 | T3 transport event reference |
| taken, executed | recipient | Effective owner's actor ID and acknowledgement reference |
| merged | git | Repository, target ref and full merge/integrated commit ID in source_ref |
| deployed | deployment | Verified deployment receipt |
| tested | business_test | Verified business_test receipt, including a failed test result |
| accepted | acceptance | Verified acceptance receipt with a positive result |

Supply the exact B1 `reference` as `receipt_ref`. Resolution checks the task in the selected store. For deployment, testing and acceptance it also checks receipt kind, verification state and time. Positive outcomes accept pass/passed, success/succeeded, the corresponding deployed/accepted code, or a full positive acceptance score such as 15/15. Evidence bodies remain with their owner. Read a referenced version with `lwc receipt show REFERENCE`. [Versioned evidence receipts](evidence-receipts.md)

Each commit is atomic within one selected database. Joined replicas use the normal signed Memory policy and synchronization protocol. A successful local application confirms local persistence. The transport source and the execution system remain responsible for their own delivery and execution guarantees.
