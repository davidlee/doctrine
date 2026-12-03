# ISS-546: compare elicit offers sizing probes for terminal items

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

`doctrine compare elicit` builds its top-K frontier from items that include
closed and done entities, then offers `sizing-probe` questions for them. Sizing
a finished item buys nothing. The human render also prints empty fields.

## Evidence

2026-12-03, default depth 8, after the first two human estimates (ISS-515,
IMP-431) existed. All four entries were sizing probes against ISS-515, each
score 0 and yield +0:

- RSK-003 (closed, done), RSK-008 (closed, fixed), SL-036 (done).
- IMP-528, which is in the frontier only through ISS-545's optionality leak.

Render: `size: IMP-528 — which is more work vs ISS-515 (est 0.74, )?` and
`reasons: … calibrate its cost against ISS-515 ( backing)`.

## Fix sketch

- Draw the frontier from actionable items only (the set `next` ranks as
  actionable), or filter terminal statuses before probing.
- Do not emit a zero-yield entry under a `candidates` state; it misstates the
  queue as productive.
- Fill or drop the empty render fields.
