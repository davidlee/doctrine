# IMP-535: Phases sized to one agent's budget, with a defined resume

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

Two halves of one gap.

1. **Sizing.** `/plan` and worker briefs size a phase past one agent's turn or
   context budget, so the run exhausts its ceiling mid-phase instead of being
   split at plan time.
2. **Recovery.** When a seat is interrupted mid-charter, resuming or
   restarting it is undefined: the whole partial comes back as one raw diff,
   and structural defects (a test inserted between a test and its doc
   comment) are caught only by full manual review.

## Evidence

6 records: doctrine (2026-09-26 to 2026-10-04), satan (2026-10-18),
malebolge (2026-10-28); one `rework`.

## Direction

- `/plan` states a sizing heuristic per phase (files touched, tests to write,
  cross-cutting diff) against the worker's budget, and splits above it.
- A seat that stops short hands back a structured partial (done, in-flight,
  remaining), and the orchestrator skills define resume vs restart.

Neighbours: IMP-518 (the planner's own turn cap), IDE-031 / SL-206 (budget-
metered driver). The quotient side of run ceilings is tracked in quotient
(IMP-015, IDE-010 → SL-006).

Origin: IMP-528 themes `phase-scope-exceeds-one-agent-budget`, `interrupted-seat-has-no-resume-procedure`.
