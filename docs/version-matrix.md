# Task version matrix

Run `lwc version-matrix --manifest matrix.json` from any directory. The command reads a task's intended combinations and supplied checkout claims. It prints fresh observations as JSON. It needs no Wiki and creates no claims, locks, assignments, Git refs or deployments.

This synthetic manifest inspects a local Host branch and a Gitea service branch in TEST. Paths in the manifest resolve relative to the manifest file. Commit IDs are full lowercase Git object IDs.

```json
{
  "task": "example-42",
  "owner": "reviewer",
  "repositories": {
    "host": {"checkout": "../host"},
    "service": {"checkout": "../service", "gitea_repo": "example/service"}
  },
  "environments": {
    "TEST": {
      "combination": {
        "host": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "service": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
      },
      "targets": [
        {
          "repo": "host", "source": "git", "branch": "test",
          "pins": {"modules/service": "service"},
          "baseline": {"sha": "cccccccccccccccccccccccccccccccccccccccc", "observed_at": "2026-11-20T12:00:00Z"}
        },
        {"repo": "service", "source": "gitea", "branch": "test"}
      ],
      "receipts": [{"kind": "business_test", "reference": "opaque-version-42"}]
    }
  },
  "claims": [{
    "checkout": "../host", "task": "example-42", "owner": "reviewer",
    "claimed_at": "2026-11-20T09:00:00Z", "expires_at": "2026-11-20T13:00:00Z",
    "recovery": "resumed"
  }]
}
```

Add a target per branch and an environment per intended combination. A Git target reads the local `refs/heads/<branch>`. A Gitea target reads the named remote branch only when the caller supplies `--gitea https://gitea.example`. Add `--authenticated` to authorize use of `LWC_GITEA_TOKEN` with that server. Only anonymous loopback endpoints may use HTTP. Each remote request has a five-second deadline.

Each target reports its observed tip, observation time, baseline change, and whether the tip contains the required commit. Distinct tips require a local Git ancestry check. Missing history, an inaccessible checkout, network failure, and ambiguous Gitea responses yield `unknown` for the affected checks. An available local branch with complete history can establish that a hotfix is missing. Squash and cherry-pick equivalence require separate evidence. Each pin compares the exact committed gitlink at the observed Host tip to the expected child SHA. Results apply to each row's observation time. The report does not acquire a cross-repository snapshot lock.

## B1 receipt references

A manifest can reference `verified_combination`, `release_artifact` and `business_test` independently. Use the full `receipt:sha256:…` from `lwc receipt record`. The matrix resolves these references directly in the selected store, including bound team spaces, and checks task, environment and kind. A pending receipt stays pending. For a verified receipt supply a result of `passed`, `failed` or `published`; the latter applies to release artifacts. Supply an explicit `combination` for multi-repository evidence. A single-repository receipt attests only its own SHA. Supply `artifact_sha256` when attesting the artifact digest.

For an external authority with opaque revision identifiers, `--receipt-index public.json` accepts an authorized projection shaped like this example. External metadata cannot override a native content-addressed receipt.

```json
{
  "opaque-version-42": {
    "task": "example-42", "environment": "TEST", "kind": "business_test",
    "observed_at": "2026-11-20T12:10:00Z", "outcome": "passed",
    "combination": {
      "host": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "service": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
    }
  }
}
```

The caller supplies a trusted projection of metadata it may disclose. References are opaque lookup keys. The adapter never dereferences an owner path, URL or private evidence body. An unavailable, malformed or wrong-scope record leaves the reference visible with status `unknown`. The caller can include an authorized `artifact_sha256` digest. Outcomes are `published`, `passed`, `failed` or `pending`. The original observation time and attested combination are preserved separately from the matrix read time. A changed branch tip does not update a receipt.

## Checkout occupancy

Include claims from all relevant tasks in the manifest. Claims on the same resolved path conflict when distinct owners have overlapping active claims at observation time. Checkout aliases are resolved on the machine running the query. Claims retain their task, owner, interval, optional `released_at`, and declared recovery state (`normal`, `interrupted`, `resumed` or `unknown`). Releasing or expiring a claim removes it from the active owner count. Occupancy covers supplied declarations only.
