# ISS-545: references with role originates_from inflates the target's optionality

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

A `references --role originates_from` edge credits its target with optionality.
The optionality pass (`src/priority/graph.rs`, "optionality: one-hop ref over
CONSEQUENCE_LABELS") sums the base score of every in-edge source over
`CONSEQUENCE_LABELS`, which includes `References`, and never checks the role.
Provenance is not consequence: an item that names its origin does not depend on
that origin being worked. ADR-018 makes `originates_from` neutral provenance.

The test `originates_from_inert_for_priority` covers only the legacy
`originates_from = [...]` field, not the role-bearing `references` edge, so it
passes while the live form leaks.

## Evidence

After the IMP-528 triage filed about 20 items with
`references --role originates_from IMP-528`, `doctrine next` ranks IMP-528
first at 8.2. It has no value and no estimate; the whole score is optionality
(`doctrine explain IMP-529` shows "IMP-528 surfaces above … optionality +8.2").
An umbrella that spawns work outranks the work.

## Fix sketch

- Exclude `references` edges with role `originates_from` from the optionality
  sum. Decide whether `concerns` counts; `implements` probably should.
- Add a test on the role-bearing form beside `originates_from_inert_for_priority`.
