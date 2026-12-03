# ISS-542: memory edit drops verification silently

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

Any `doctrine memory edit` change, including metadata only or `--body`, resets
the memory to unverified and clears its verified/reviewed markers without
saying so.

## Evidence

3 records, this repo, 2026-08-12 to 2026-10-04; one `rework`.

## Two parts

1. **Now:** report the dropped verification in the edit's output. Cheap,
   independent of SL-232.
2. **After SL-232:** under DEC-371 the stamp covers the claim set, which
   excludes `memory.toml`, so a metadata-only edit should not reset it at all.
   Settle with SL-232.

Origin: IMP-528 theme `memory-edit-silently-clears-verification`.
