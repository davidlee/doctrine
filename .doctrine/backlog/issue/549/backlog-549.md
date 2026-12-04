# ISS-549: Demote knob leaves prior-only sizing subjects unprobed

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

ADR-015 §1 says that with `compare.demote_agent_evidence` set, agent and
migrated cost claims stay probe-eligible. In code, the shell's knob-on loop
(`build_elicit_inputs`, `src/commands/compare.rs`) feeds priors into
`estimated_costs` only. `item_costing` still marks a prior-only item bare
(`src/priority/graph.rs`), and the est-row gate then suppresses its sizing
probe (`src/priority/elicit.rs` `sizing_probe_candidates`). Flipping the
knob therefore changes nothing for a prior-only subject.

Surfaced by RV-434 `F-7` (SL-288 design review). SL-288 preserves the
behaviour and pins the target pool under both settings. Shape: decide
whether ADR-015 §1 or the code is right (SL-222 E10 separates target
admission from subject retirement), then align the other.
