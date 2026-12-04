# Implementation Plan SL-288: Elicit frontier and gauge fallback

Prose companion to `plan.toml`. Narrative only — no queried data lives here
(the storage rule); the phase list, criteria, verification, and links are
authored in the TOML. Use this for the plan's rationale and sequencing.
<!-- Reference forms: `lib:reference/glossary.md` § reference forms. -->

## Overview

Six phases. One governance phase, then three code tracks that share one seam
(the value ladder):

```text
PHASE-01 REV (DEC-423, approval)
   │
   ▼
PHASE-02 one value ladder (sec-2) ─────────────┐
   │                                           │
   ▼                                           ▼
PHASE-03 rankable frontier,          PHASE-05 gauge disclosure core (sec-3, pure)
         terminal exclusion (sec-4)            │
   │                                           ▼
   ▼                                 PHASE-06 GaugeCheck on every value write
PHASE-04 state, conflicts, tier (sec-4)        (sec-3 shell; RV-434 F-4 probe)
```

Design commitments, their satisfying exit criteria, and the proofs are in
`commitment-ledger.toml`.

## Sequencing & Rationale

- **PHASE-01 first.** DEC-423: the REV is authored and approved before code
  that depends on it. PHASE-02 changes the governed order (ADR-015 §1) and
  PHASE-03/04 implement the new SPEC-024 elicit requirement, so both entry
  gates cite the approval. The REV is *applied* (target text hand-edited) at
  `/reconcile`, per that skill's approve-and-apply step, so canon text changes
  with the code at close rather than ahead of it.
- **PHASE-02 before everything else in code.** It is the one behaviour change
  scores feel (DEC-422). Landing it alone gives a clean golden-attribution
  baseline ("ladder" cause), which PHASE-03/04 then read their own diffs
  against. PHASE-05 needs it: `gauge_members` keys on `ValueGauge`, which only
  means "no prior" under the new ladder.
- **Elicit split in two (03, 04).** PHASE-03 changes membership (what can be
  asked); PHASE-04 changes reporting (state, counts, labels). Splitting keeps
  each golden diff attributable to one sec-4 rule family, and each phase is a
  reviewable size.
- **Disclosure split in two (05, 06).** PHASE-05 is pure and testable over
  in-memory pipelines; PHASE-06 is the shell (I/O, degraded reads, five verbs).
  RV-434 F-4's probe criterion sits on PHASE-06 — the first phase that wires a
  durable write to the post-write disclosure, as its placement constraint
  requires.
- **Parallel candidates.** After PHASE-02, the elicit track (03→04) and the
  disclosure track (05→06) share no commitment dependency. Surfaces overlap
  only in `src/priority/surface.rs` (03 edits the rankable call sites; 05 adds
  new functions) and `src/commands/compare.rs` (03/04 elicit; 06 writes).
  Default is serial; parallelise only with care over those two files.

## Notes

- **Plan-time variance (C-13).** Design sec-4 counts four copies of the
  `actionable && !promoted` predicate. The current tree has a fifth live copy
  in `src/priority/findings.rs` (`frontier_order_of`). PHASE-03 routes it
  through `channels::rankable` too; intent holds.
- **Research advisory.** `doctrine slice research 288` reports drift, because
  `design.md` was added and the scope edited after the research round. Plan-
  time re-grep of every concrete path and symbol in `design.md` resolved
  against the current tree, so the drift is the design itself, not stale
  facts.
- **PHASE-06/EX-9** comes from the slice scope's Verification section (live
  `explain IMP-431`), not the design, so it has no commitment row. IMP-431
  now carries a human value (design sec-2), so it checks only that nothing
  regressed.
- **Golden attribution** (PHASE-02/03/04) is recorded in `notes.md`, one
  block per phase, per design sec-7's cause taxonomy.
