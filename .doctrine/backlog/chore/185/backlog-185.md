# CHR-185: Shared priority test fixture module

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

SL-288 duplicated priority/elicit/compare test fixtures across the test modules
of `src/priority/graph.rs`, `surface.rs`, `elicit.rs`, `src/commands/compare.rs`
and `facet.rs`. The levers for building a priority fixture are undocumented and
cost test writers many iterations (SL-288 friction observation). Extract one
shared `#[cfg(test)]` fixture builder.
