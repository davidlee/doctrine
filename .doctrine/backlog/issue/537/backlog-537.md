# ISS-537: memory record fails hashing an untracked directory

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

`doctrine memory record` (CLI and MCP `memory_record`) captures a tree anchor by
running `git hash-object` over untracked paths. An untracked directory, such
as a linked worktree under `.worktrees/`, makes it fail ("Unable to hash"),
and the memory cannot be minted at all.

## Evidence

3 records, nemesis, 2026-11-16 to 2026-11-17; all `blocked`.

## Sequencing

DEC-371 retires the whole-tree anchor for verify; SL-232 (proposed) implements
it. If SL-232 also removes record-time anchor capture this item is moot; check
when SL-232 lands. If it does not, skip non-file untracked entries (or hash
only the claim set).

Origin: IMP-528 theme `memory-record-anchor-hashes-untracked-path`.
