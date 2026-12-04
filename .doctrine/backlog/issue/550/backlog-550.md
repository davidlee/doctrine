# ISS-550: Projection P3 debug_assert reachable via gauge step 0 or extreme anchor

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

Source: RV-437 F-1 (Codex, SL-288 code review).

`[priority.gauge] step` clamps through `clamp_general` (src/priority/config.rs
~366), which accepts 0.0. With step 0, or a finite human anchor so large
(~1e20) that subtracting the step rounds back to the anchor, an unanchored
successor of an anchored class gets the anchor's exact value and the P3
`debug_assert!` in `src/comparison/project.rs` (~381) fires in a debug build.
Pre-existing for every pipeline reader (`explain`, `next`); SL-288 adds a new
exposure: since PHASE-06/07 the comparison-row writers build the post-write
pipeline AFTER the append, so a debug build can panic (non-zero exit) after
a durable write. Release builds are unaffected (debug_assert compiled out).

Fix options: floor `gauge.step` at a positive minimum; reject/clamp value
magnitudes so step arithmetic stays representable; or make P3's check a
degraded-placement diagnostic. project.rs placement maths was frozen for
SL-288 (design sec-6), hence deferred.
