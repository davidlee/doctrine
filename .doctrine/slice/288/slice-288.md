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

1. **Frontier (ISS-546).** The elicit band is the set `next` ranks
   (actionable, not promoted). Anchor-review and claim-reprobe sources skip
   terminal subjects. No terminal item is offered.
2. **Honest state (ISS-546).** The state follows yield only: `candidates`
   needs a positive-yield comparison or anchor review. Pending human conflicts
   are counted beside the state, not folded into it.
3. **Render (ISS-546).** No empty fields in the human render; the sizing
   target's tier comes from the estimate claims and cannot be empty.
4. **Gauge fallback (ISS-547).** On the value ladder, a gauge-provenance
   projection ranks below the agent prior, as the estimate ladder already
   does (DEC-422). One shared ladder walk feeds both scores and `explain`.
   Every value-domain write (`compare record`/`withdraw`, `value
   set`/`pin`/`clear`) names any member left on the gauge (DEC-424).
5. **Governance (DEC-423).** One REV amends ADR-015 §1 (resolution order) and
   §5 (explain names the gauge), and adds a SPEC-024 requirement for the elicit
   frontier, state and conflict disclosure.

## Non-Goals

- Rater-tier marker in the `next` estimate column (IMP-537).
- Re-ranking or retuning priority weights.
- Elicitation UX beyond the frontier, state and render fixes.

## Affected surface

See `design.md` sec-6 (code impact) for the per-path changes.

## Risks and open questions

- DEC-422 changes scores wherever an anchor-free component holds an item with
  an agent prior. Golden outputs may move; each diff needs review.
- Accepted residual: in an anchor-free component, human order evidence shapes
  no value for items that have priors (design sec-8).
- Frontier mechanics are established in `research/research.md`.

## Verification

- A test corpus with terminal items yields no probe for them.
- A corpus whose only entries are sizing probes or zero-yield conflicts
  reports `stalled` or `stable`, with pending conflicts counted.
- The ISS-547 scenario (human equal over two agent-anchored items) produces
  the chosen behaviour, and `explain` discloses the value source.
- The live corpus: `compare elicit` offers no terminal items, and
  `explain IMP-431` no longer shows an undisclosed 1.0.

## Summary

## Follow-Ups
