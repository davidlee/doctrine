# Implementation Plan SL-288: Elicit frontier and gauge fallback

Prose companion to `plan.toml`. Narrative only — no queried data lives here
(the storage rule); the phase list, criteria, verification, and links are
authored in the TOML. Use this for the plan's rationale and sequencing.
<!-- Reference forms: `lib:reference/glossary.md` § reference forms. -->

## Overview

Seven phases, executed serially. One governance phase, then three code
tracks that share one seam (the value ladder):

```text
PHASE-01 REV (DEC-423, user approval)
   ▼
PHASE-02 one value ladder (sec-2)
   ▼
PHASE-03 rankable frontier, terminal exclusion (sec-4)
   ▼
PHASE-04 state, conflicts, sizing tier (sec-4)
   ▼
PHASE-05 gauge disclosure core — pure (sec-3)
   ▼
PHASE-06 GaugeCheck + compare record/withdraw (sec-3 shell; RV-434 F-4 probe)
   ▼
PHASE-07 value set/pin/clear; slice-wide freeze check; live witness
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
  each golden diff attributable to one sec-4 rule family. PHASE-03 keeps the
  old "any entries ⇒ candidates" state rule, so it ends green on its own.
- **Disclosure in three (05, 06, 07).** PHASE-05 is pure and testable over
  in-memory pipelines. PHASE-06 builds the shell helper and the graph.rs
  pipeline-from-scan seam it needs, and wires the two compare verbs; it is
  the first phase that wires a durable write to the disclosure, so it hosts
  RV-434 F-4's probe. PHASE-07 wires the value verbs, which need signature
  changes (`record_anchor` / `record_tombstones` return the session) and
  read-reuse in their validation helpers.
- **Serial, deliberately.** PHASE-07's freeze check (design sec-6
  "Not changed") reads every slice commit, so it must run last. The one
  parallel option worth knowing: `component_entities` and `touched_subjects`
  (PHASE-05) need neither the REV nor the new ladder, so they could start
  while PHASE-01 waits on approval. Not planned that way; the gain is small.

## Notes

- **Plan-time variances** (commitment ledger): a fifth live copy of the
  rankable predicate in `src/priority/findings.rs` (C-13); a graph.rs
  pipeline-from-scan seam not named in sec-6 (C-28); `GaugeCheck::disclose`
  returns lines rather than printing, and the anchor/tombstone writers return
  their session (C-27); RV-434 F-4's response restated to the single-read
  design (C-33 retired → C-37).
- **Estimate verbs are not disclosure sites.** `estimate set/pin/clear` also
  write comparison rows, but capture lets an anchor supersede only an anchor
  of the same domain (`validate_anchor_supersedes`). So through the CLI they
  cannot change any value row's resolution. The cross-domain case design
  sec-3 names — an estimate row retiring a value anchor — arrives through
  `compare record --supersedes`, which PHASE-06 covers. **Corpus boundary:**
  an estimate anchor that supersedes a value row can exist only in a
  hand-edited or imported session (session parse does not re-check the
  edge). Tombstoning such a row from an estimate verb is outside the
  disclosure's contract (RV-435 F-14). The estimate verbs share
  `record_anchor` / `record_tombstones`, so PHASE-07/EX-9 pins their
  behaviour unchanged (RV-436 F-9).
- **Research advisory.** `doctrine slice research 288` reports drift, because
  `design.md` was added and the scope edited after the research round. Plan-
  time re-grep of every concrete path and symbol in `design.md` resolved
  against the current tree, so the drift is the design itself, not stale
  facts.
- **PHASE-07/EX-5** comes from the slice scope's Verification section (live
  `explain IMP-431`), not the design, so it has no commitment row. IMP-431
  now carries a human value, so it is a preservation witness only; the
  gauge-to-prior change is proved by PHASE-02's fixture.
- **Exits with no commitment row**, resolved explicitly: the gate exits
  ("`doctrine check gate` is green") carry the project's phase-end rule
  (AGENTS.md), not a design commitment, and each is proved by a VA that reads
  the recorded gate run; PHASE-07/EX-5 comes from the slice scope; PHASE-07/
  EX-9 is behaviour preservation for callers the design does not name.
- **Retired criterion ids.** PHASE-06's EX-8, EX-9, VT-2, VA-1 and VA-2 moved
  or changed meaning at plan review; they are not reused (RV-435 F-15). Their
  checks live at PHASE-07/EX-4, EX-5, VT-1, VA-1 and VA-2.
- **Golden attribution** (PHASE-02/03/04) is recorded in `notes.md`, one
  block per phase, per design sec-7's cause taxonomy.
