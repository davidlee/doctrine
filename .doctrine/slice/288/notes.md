# Notes SL-288: Elicit frontier and gauge fallback

Durable per-slice scratchpad — tracked in git. The place to lift anything from a
disposable phase sheet (`.doctrine/state/.../phase-NN.md`) that must survive
`rm -rf` before the slice close-out audit harvests it.

## Harvest
<!-- single-copy: updated in place each harvest; ids only, never restated content -->
fresh-as-of: 2026-12-03 · design/inquiring · 4b6e54b99

### Produced
- Scoped from ISS-546, ISS-547 (filed in IMP-528's elicitation session); ISS-544 fixed separately (`e40d2dc81`), ISS-545 fixed pre-slice (`3d71effde`).
- Research round: `research/research.md` (gitignored) — frontier, state and ladder mechanics, ✓-verified.
- Design inquiry settled: DEC-422, DEC-423, DEC-424 (commit for scope + DECs on edge).
- No code yet; gate not applicable.

### Learned
- Value ladder (`src/priority/graph.rs` `effective_raw_value`) lets gauge shadow the agent prior; `est_cost` does not — the asymmetry DEC-422 removes.

### Open
- DEC-423 — REV to author (ADR-015 §1/§5 + SPEC-024 elicit requirement) before or alongside code.

## Review passes

- RV-434 (Codex, strong tier, effort high): 6 rounds, 10 findings; 9 verified,
  F-4 answered on the probe route (verified after `slice phases`).
- A further pass is not needed before planning. If one is run, it would probe
  the two mechanisms the pass reshaped most: the sec-3 row-status diff
  (`touched_subjects` over an in-memory post pipeline) against supersession
  chains longer than one hop, and the sec-4 evidence-bounded order wording
  against `query::determined`'s unbounded-side limits. Both are better
  settled by the sec-7 tests at execution than by more prose review.
