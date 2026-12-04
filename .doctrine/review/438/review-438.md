# Review RV-438 — reconciliation of SL-288

Adversarial-review ledger. Structured findings live in the sister
ledger toml; this prose companion carries the reviewer's framing.

## Brief

<!-- Pre-reading + lines of attack: what this review is probing, the invariants
     it must hold the subject to, and where the bodies are likely buried. Seeded
     at `review new`; the reviewer fills it before raising findings. -->

Mode: conformance self-audit. Surface: primary worktree, `edge` @ 537f9d018
(not dispatched; no candidate branch).

Lines of attack:

1. **Path conformance** — `slice conformance 288` undeclared/undelivered
   cells against design sec-6.
2. **Verification evidence** — `doctrine check gate` on the current tree;
   `slice verify-vt 288` (14 VTs); VA evidence per phase in notes.md
   § Implementation run; commitment ledger C-01..C-43 each mapped to a
   satisfying exit.
3. **Design ↔ governance drift** — every Autonomy-log line marked
   deferred / escalated / flag-for-audit: the DEC-425 ruling against
   REV-077 FR-005, QUE-230 (dead anchor-review arm), SPEC-024 prose naming
   deleted `load_pipeline`, ADR-015 §1 absent-value bullet, RV-437 F-5.
4. **Out-of-design edits** — store.rs, wire.rs, findings.rs.

Invariants held: STD-003 (no silent degraded read), ADR-015 resolution
order as REV-077 states it, ADR-001 layering, frozen files (design sec-6)
untouched beyond declared additive hunks.

## Synthesis

SL-288 delivers what its design promised. Gate and all 14 VTs pass on the
current tree; every phase's VA evidence is recorded in notes.md
§ Implementation run; all 43 commitments map to satisfying exits; no golden
moved (attribution sections per phase); frozen files untouched beyond the
declared additive hunks (PHASE-07 VA-1). RV-437 already reviewed the
disclosure code (PHASE-05..07).

No code finding. Every finding is either governance text lagging the code
(F-1..F-3), registry under-declaration (F-4), or an accepted gap (F-5, F-6).

- **F-1 (major)** is the one that matters: REV-077 is approved but its FR-005
  would, if applied verbatim, contradict both the landed code and the user's
  DEC-425 ruling. It must be narrowed before apply.
- F-2 / F-3 are drift that REV-077 does not reach; reconcile picks the
  vehicle (extend REV-077, needing re-approval, or a companion REV).
- F-5 (QUE-230) is a possibly dead, harmless arm; F-6 a test-strength gap.

Standing risks: QUE-230 unresolved; ISS-550 (debug_assert reachable
post-append in a frozen file) and ISS-551 (load_sessions drops dir-entry
errors) remain open backlog, out of scope here.

## Reconciliation Brief

### Per-slice (direct edit)
- F-4: `doctrine slice selector add 288 src/priority/findings.rs
  src/comparison/store.rs src/comparison/wire.rs` (design-target intent) —
  the load-bearing change; mirror in design.md sec-6 with one line each
  (rankable caller; load_pipeline deletion; Clone derives).

### Governance/spec (REV)
- F-1: REV-077 introduce-row SPEC-024 FR-005 — narrow "no terminal subject"
  to: terminal items are never comparison or sizing subjects or targets;
  anchor-review and claim-reprobe questions on a terminal (incl. promoted)
  item stay offered while its evidence bounds live items. Settle DEC-425
  (proposed → accepted). Then apply REV-077.
- F-2: SPEC-024 narrative (~:103, :170, :198) — replace `load_pipeline`
  with `load_sessions` + `graph::pipeline_from_scan`.
- F-3: ADR-015 §1 absent-value bullet — restate under the new ladder
  (gauge below agent and migrated priors).
- F-2/F-3 vehicle: extend REV-077 (re-approval) or one companion REV;
  `doctrine boot` after landing.

## Reconciliation Outcome

User chose option (a) — amend REV-077 — and option 1 (FR-005 matches the
landed code: promoted-only exemption), approving the drafted text on
2026-12-04 ("option 1 appproved").

### Direct edits applied
- SL-288 selectors: `slice selector add 288 --intent design-target`
  src/priority/findings.rs, src/comparison/store.rs, src/comparison/wire.rs;
  design.md sec-6 mirror rows added. Conformance: 0 undeclared code paths,
  12 conformant (F-4).

### REVs completed
- REV-077: amended (FR-005 narrowed; Edit 2.1 After corrected; Edits 1.4
  and 2.3 added; reconcile narrative), re-approved, applied, all five rows
  hand-landed, status done. ADR-015 §1/§4/§5, SPEC-024 (responsibilities,
  value-derivation section, three `load_pipeline` passages), REQ-344,
  PRD-011 edited; SPEC-024 FR-005 introduced as REQ-486 (active). Covers
  F-1, F-2, F-3.
- DEC-425: choice text corrected from "terminal (incl. promoted)" to
  promoted-only to match the code and the ruling; status accepted.
- `doctrine boot` regenerated; `doctrine validate` clean.

### Withdrawn / tolerated
- F-5: tolerated — possibly dead anchor-review arm; QUE-230 owns it.
- F-6: tolerated — no read/append interleaving test (as RV-437 F-5).
