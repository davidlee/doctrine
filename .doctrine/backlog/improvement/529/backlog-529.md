# IMP-529: Observation records capture the doctrine version that recorded them

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## Context

Friction records carry no Doctrine version. The IMP-528 theme pass cannot tell
a regression from a client repo running an older installed binary. Example:
ISS-507 made `memory retrieve` accept a positional query on 2026-10-01. Eleven
later records from `org-incremental-writing` and `oubliette` (2026-10-03 to
2026-10-18) still report the refusal. The current binary accepts the query, so
these are almost certainly stale installs, but no record says so.

## Approach

Capture the recording binary's version (crate version, plus the git describe
when built from source) automatically in the `execution` facet. It is
provenance, so it fits DEC-015 (provenance is a typed facet) and SPEC-028.
Readers then compare a record's version with the fixing release.

## Relations

- IMP-528: the observation ledger, whose theme status checks need this.
- SPEC-028: observation ledger spec. DEC-036: the V1 facet set.
