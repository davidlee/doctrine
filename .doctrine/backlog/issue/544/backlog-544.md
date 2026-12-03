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
