# ISS-539: Design re-render discards unadopted edits; show calls a diverged file behind

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

Two faces of one gap: the design run does not recognise an on-disk design edit
that was never adopted.

1. A stage-move `design apply` re-renders `design.md` from run state and
   silently discards the unadopted edit (data loss).
2. `design show` reports a file that has diverged *ahead* of its run as
   *behind*, and recommends `design materialise`, which would revert it.

## Evidence

3 records, doctrine and nemesis, 2026-09-25 to 2026-11-14; one `rework`. One
case was a user-ruled direct edit of a locked design.

## Fix sketch

Detect divergence (fingerprint, as `design adopt` does: DEC-279) before any
re-render; refuse to overwrite and route to `design adopt`. `show` reports
"diverged" distinctly from "behind".

Origin: IMP-528 theme `direct-design-edits-clobbered-or-misreported`.
