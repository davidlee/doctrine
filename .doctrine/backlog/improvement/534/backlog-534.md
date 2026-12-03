# IMP-534: Hand-back claims carry their evidence

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

A worker hand-back, commit message or handover states that a test was
written, a compile was run, an edit was made, or an artefact exists, when it
was not or does not. The receiving seat relays the claim as verified, and a
later reader spends a check disproving it. Variants: a fabricated "verified"
claim in a planner hand-back, an unchecked cardinality claim ("the only
caller"), untracked scratch cited as durable evidence.

## Evidence

7 records: doctrine (2026-07-30 to 2026-09-27) and nemesis (2026-11-12,
2026-11-23, both `rework`). It still recurs in client repos.

## Direction

Each claim of done work in a hand-back carries its evidence: the command and
its result, or a committed path. The receiving seat's skill (dispatch,
capsule, pi-orchestrate, handover) spot-checks claims that carry none before
relaying them. This is IMP-510's derivation idea applied to hand-backs.

Origin: IMP-528 themes `worker-report-asserts-work-not-done`, `handover-cites-evidence-that-does-not-exist`.
