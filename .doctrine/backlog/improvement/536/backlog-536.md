# IMP-536: memory validate flags memories citing paths the tree no longer has

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

Memories keep naming paths, embed roots, removed tools and status vocabularies
that the tree no longer has. Nothing re-validates them, so an agent following
a load-bearing memory must disprove it by hand mid-task. A stale memory at
high severity is surfaced on every matching shell call.

`doctrine memory validate` checks dangling relations, stale verification and
draft expiry. It does not check that the paths a memory scopes to, or cites in
its body, still exist.

## Evidence

5 records, this repo, 2026-08-03 to 2026-10-16. Examples: a memory naming
the deleted `src/skills.rs`; a memory blaming grep corruption on a removed
output proxy; a signpost listing decision statuses the corpus does not use.
CHR-021 and CHR-073 were one-off audits that fixed specific memories; the
class recurred after them.

## Direction

`memory validate` (and retrieve's staleness column) flag a memory whose
`scope.paths` or body-cited repo paths are absent at HEAD. Paths only; symbol
and vocabulary drift stay with `/reviewing-memory`. Distinct from SL-232,
which covers the attestation stamp, not content liveness.

Origin: IMP-528 theme `memory-content-drifts-from-tree`.
