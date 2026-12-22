# IMP-538: Declare the review header fields in show --json a stable contract for outside tools

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

**Consumer:** postal (`~/dev/postal`, IDE-002). Postal's broker will run a review ledger as the referee of a rally between two agents: it reads whose turn it is and whether the review has ended, and wakes the agent that holds the turn.

**Fields relied on**, from `doctrine show RV-NNN --json` (and `review show --json`, the same `ReviewView`):

| Field | Values | Postal's use |
|---|---|---|
| `review.awaiting` | `raiser` / `responder` / `none` | whose turn |
| `review.concluded` | bool | rally over |
| `review.raiser`, `review.responder` | agent name | which agent plays each role |

**Today:** SPEC-032 § Read surface makes `ReviewView` the one read shape, which is most of the way there. Nothing says its field names are stable for tools outside doctrine, and no test pins the JSON keys. A rename would break postal silently.

**Ask:**

- State in SPEC-032 that these header fields, and the `awaiting` values, are an external contract.
- Add a test that pins their JSON names and values.
- Keep `awaiting` a "routing convenience, never a gate" (`src/review/turn.rs`). Postal uses it only for routing.

**Related finding:** RV-037 in postal records `responder = orrery.54`, but the responder was postal.15. The cause is postal's ISS-004: a pre-spawned Claude Code session inherited another launch's postal identity. That's not a doctrine defect, but it shows ledger names come from the caller and are only as good as its identity.
