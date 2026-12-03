# Elicit frontier and gauge fallback

## Context

The first human elicitation session (IMP-528, 2026-12-03) showed two ways the
priority surfaces misreport their evidence:

- **ISS-546.** `doctrine compare elicit` draws its top-K frontier from a set
  that includes closed and done entities. It offered zero-yield sizing probes
  for RSK-003, RSK-008 and SL-036 under a `candidates` state, and its render
  printed empty fields (`(est 0.74, )`, `( backing)`).
- **ISS-547.** A human `--equal` comparison between IMP-431 and IMP-430 (agent
  values 2.0 and 3.0) left a component with human order evidence and no human
  anchor. Both values fell to the gauge default (1.0) and IMP-431's score fell
  from 2.1 to 0.9. Nothing at record time or in `explain`/`next` warned.

Both are undisclosed degraded reads (STD-003) that make elicitation
untrustworthy. Elicitation for IMP-528 is paused until this lands.

ISS-544 (agent estimate hidden from `explain`/`next`) was in the original
grouping. It was fixed separately in `e40d2dc81` and is out of scope.

## Scope & Objectives

1. **Frontier (ISS-546).** The elicit queue probes only items `next` would
   rank as actionable. No terminal item is offered.
2. **Honest state (ISS-546).** A queue whose every entry yields zero does not
   report `candidates`.
3. **Render (ISS-546).** No empty fields in the human render.
4. **Gauge fallback (ISS-547).** Decide and implement one behaviour for a
   component that has human order evidence but no human anchor:
   - (a) agent anchors calibrate the scale under human order, or
   - (b) keep the gauge and disclose it, at record time and in
     `explain`/`next`.
   The choice is a `/design` decision. It touches ADR-015 (multi-dimensional
   priority scoring and its value provenance amendment, REV-022) and SPEC-024
   (comparison engine).

## Non-Goals

- Rater-tier marker in the `next` estimate column (IMP-537).
- Re-ranking or retuning priority weights.
- Elicitation UX beyond the frontier, state and render fixes.

## Affected surface

- `src/priority/elicit.rs` — frontier, entry kinds, state.
- `src/commands/compare.rs` — elicit render, `compare record` warning.
- `src/comparison/project.rs` — gauge fallback.
- `src/priority/surface.rs` — value-source reason in `explain`/`next`.

## Risks and open questions

- Option (a) changes scores across the corpus wherever human comparisons
  exist. Golden outputs will move; the diffs need review.
- How the frontier is built today (why terminal items enter) is unverified.
  The research round should establish it.

## Verification

- A test corpus with terminal items yields no probe for them.
- A corpus whose only entries have zero yield reports `stalled`, not
  `candidates`.
- The ISS-547 scenario (human equal over two agent-anchored items) produces
  the chosen behaviour, and `explain` discloses the value source.
- The live corpus: `compare elicit` offers no terminal items, and
  `explain IMP-431` no longer shows an undisclosed 1.0.

## Summary

## Follow-Ups
