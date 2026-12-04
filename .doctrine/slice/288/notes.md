# Notes SL-288: Elicit frontier and gauge fallback

Durable per-slice scratchpad — tracked in git. The place to lift anything from a
disposable phase sheet (`.doctrine/state/.../phase-NN.md`) that must survive
`rm -rf` before the slice close-out audit harvests it.

## Harvest
<!-- single-copy: updated in place each harvest; ids only, never restated content -->
fresh-as-of: 2026-12-04 · design/locked → plan · c674be9d8

### Produced
- Design locked (run dr-01a23bb8, 8 sections; `design.md`) — commits c34abbe9c..c674be9d8. No code yet; gate not applicable.
- inq-8/9/10 settled with the user (state from yield + conflicts count; sizing tier from estimate claims; terminal subjects excluded from conflict sources).
- DEC-424 amended (row-status rule over all comparison writes).
- RV-434 design review (Codex): conducted; 9 verified, F-4 answered on probe route.
- minted: ISS-549 — demote knob vs prior-only sizing subjects (pre-existing). ISS-492 annotated with the root loader site.

### Learned
- mem.fact.comparison.supersession-domain-agnostic — row effects are not bounded by the writing verb's domain.
- `value_rung` shared classifier removes the ladder-twin drift class (design sec-2).

### Open
- RV-434 F-4 — probe criterion (unparseable superseder → "incomplete" note) must be transcribed onto a phase criterion at `/plan`; verify after `slice phases`.
- DEC-423 — the REV (ADR-015 §1/§4/§5, SPEC-024 ×2 + new REQ, REQ-344, PRD-011) lands before dependent code.

## Review passes

- RV-434 (Codex, strong tier, effort high): 6 rounds, 10 findings; 9 verified,
  F-4 answered on the probe route (verified after `slice phases`).
- A further pass is not needed before planning. If one is run, it would probe
  the two mechanisms the pass reshaped most: the sec-3 row-status diff
  (`touched_subjects` over an in-memory post pipeline) against supersession
  chains longer than one hop, and the sec-4 evidence-bounded order wording
  against `query::determined`'s unbounded-side limits. Both are better
  settled by the sec-7 tests at execution than by more prose review.
