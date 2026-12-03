# ISS-543: install --dry-run reports a write for every managed file on a converged tree

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

`doctrine install --dry-run` on a converged tree still reports `would write`
for every managed file, so its preview cannot serve as a no-op check: a
converged tree and a drifted one look the same, and the only proof is a live
install.

## Evidence

- 2026-12-03, this repo: `install --dry-run` prints 40 `would write` rows
  (first: `.doctrine/agents/claude/capsule-orchestrator.md`).
- `src/install_ownership.rs`: `plan` seeds a write for every wanted member;
  test `plan_writes_every_member_of_selected_set` pins that.
- Records: 3, this repo, 2026-10-16.

## History

SL-281 (install artefact ownership) fixed the other two symptoms of the
same theme: link lines for shadowed paths, and named `would prune <path>`
rows. This is the remaining one: an incomplete fix, not a regression.

## Fix sketch

Plan a write only when the target's bytes differ from the member's, and
report unchanged members as such (or as a count with `--verbose` naming them).

Origin: IMP-528 theme `install-dry-run-plan-unfaithful`.
