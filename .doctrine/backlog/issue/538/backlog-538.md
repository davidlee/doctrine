# ISS-538: Worktree fork, import and land guard whole-tree cleanliness

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

`doctrine worktree fork`, `worktree import` and `worktree land` each require a
whole-tree clean check, with no pathspec. Another agent's uncommitted files in
the shared primary tree therefore block path-disjoint solo work: a
conflict-free land is refused as `tree-unclean`.

## Evidence

4 records, all in this repo, 2026-08-14 to 2026-10-23; 3 `blocked`. A phase
could not be completed while foreign dirt sat in the tree.

## Fix sketch

Scope each guard to the paths the operation touches (the imported delta, the
landed diff), and report foreign dirt as advisory. Related principle: DEC-371
(a check claims no more than it measured).

Origin: IMP-528 theme `whole-tree-dirt-guard-blocks-concurrent-work`.
