# ISS-544: explain and next hide the agent estimate that divides the score

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

`doctrine next` and `doctrine explain` hide the agent-tier estimate even though
it divides the score. `est_cost` (`src/priority/graph.rs`) uses rung r3, the
agent prior, as the divisor. `cost_source_reason` (`src/priority/surface.rs`)
returns `None` whenever `pipeline.estimate.projection` is empty. The projection
fills only from pairwise `compare --frame more-work` rows, so a corpus with
agent estimates but no pairwise estimate rows shows no cost at all.

## Evidence

- `doctrine next`: the estimate column is `·` on every row, after 74 items got
  `estimate set --rater agent` (IMP-528, commit `1532327e4`).
- `doctrine explain IMP-529`: `value 2.0` but `score: 0.4 [value 0.4]`. The
  hidden divisor is about 5. No cost line is printed.

This is a degraded read that is not disclosed (STD-003).

## Fix sketch

- Drop the empty-projection gate in `cost_source_reason`, or narrow it so the
  prior rungs (r3/r4) still render a cost source.
- Fill the `next` estimate column from the same resolved cost.
- The gate exists to keep pre-SL-219 `explain` goldens byte-identical. Those
  goldens change; regenerate them and check each diff only adds a cost line.

## Resolution

Fixed without a slice (small item, user-approved sketch, 2026-12-03).

- **One ladder.** `resolve_cost_reason` (`src/priority/surface.rs`) is now the
  single walk over rungs 1–4. `cost_source_reason` (explain, `next`) and
  `estimate_line_from_pipeline` (`show`) both call it. It mirrors
  `resolve_value_reason`. The old parallel `pipeline_cost_reason` is gone. That
  copy also hardcoded `beta: 0.65` instead of reading `[priority.estimate]
  skew`, and showed projected items without bounds or gauge items at the gauge
  cost.
- **Narrowed gate.** `has_estimate_evidence` replaces the empty-projection
  check. The cost block is silent only when the corpus has no estimate
  evidence at all (no projection, no anchored claim, no prior). Then every item
  shares the same bare-anchor divisor and nothing is ranked by it, so
  pre-SL-219 goldens stay byte-identical. With any evidence, every
  value-bearing item discloses its rung, including the bare anchor.
- `show` never renders the bare-anchor rung: that rung is a divisor, not an
  estimate of the entity.
- `estimate_line_from_pipeline` now takes `&EstimateCost`. Its callers in
  `lazyspec.rs` and `retrieve.rs` load it once, next to the pipeline.

Tests: three new tests in `priority::surface::tests`. They cover an agent
prior without pairwise rows in explain and in show, and the bare anchor beside
a lone prior. No golden changed.

Verified on this repo: `doctrine explain IMP-529` prints
`est_cost 5.0 — agent claim`; the `next` estimate column is filled.
