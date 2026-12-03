# IMP-537: next estimate column does not mark rater tier

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

The `doctrine next` value column marks where each value came from (`!` pin,
bare for human, `~` agent, `°` migrated, `≈` projected, `^` gauge, `*`
default). See `value_cell_parts` in `src/priority/render.rs`. The estimate
column (`estimate_cell_from_reason`) has no such marker. An agent guess and a
human estimate look the same.

Surfaced while fixing ISS-544. The user would ideally like agent and human
scoring told apart visually, possibly by colour.

## Options

1. Reuse the value-cell glyphs on the estimate cell. This is cheap and
   consistent. Rename the `VALUE_MARKER_*` constants to rater-tier or
   provenance markers that both columns share (DRY). Row goldens change.
2. Colour by tier (for example, agent dimmed) through the `listing`
   column-colour seam. This needs a colour-free fallback, because pipes and
   `--color never` lose it. It would apply to both columns.

Also consider: a claim's bounds are degenerate, so it renders as
`81.0 - 81.0`. A single value would read better.
