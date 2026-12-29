# IDE-071: Record who proposed a record or asserted an edge

## Gap

A knowledge record has no field for who proposed it, and a relation edge has none
for who asserted it. An edge an agent inferred looks the same as one a person
stated.

## Evidence

External agent trial, 2026-12-30, 0.48.3:

- 4 of 4 agents recording an undecided proposal could name the proposer only in
  free text.
- 4 of 4 agents asked only to record a result as evidence also added a `supports`
  edge to an existing hypothesis. Each disclosed it in its report; the stored edge
  does not.

## Direction

Mark the agent's reading as such; do not forbid it. Noticing that evidence bears
on a hypothesis is useful.

Not ready to build. Attribution would be self-reported, so its worth depends on
what a reader does with it. `RFC-020` (ledgered facet claims) already separates
agent from human claims for value and estimate, and `RFC-022` covers agent trust
without human attestation. Settle there whether this extends to edges before
adding a field.
