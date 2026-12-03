# IMP-528: Cross-repo observation annotation ledger

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## Context

Prioritising the backlog keeps prompting throwaway research over friction
observations, and the cost grows with the corpus (1,179 unique records across
nine repos on 2026-12-03). The durable-core RFC draft also needs a friction
census as its evidence base.

## Approach

Classify each record once, keep the result, and answer later questions by
query. Research tooling outside the product: `scripts/obs_ledger.py`,
`research/observation-ledger/` (README holds the layers and the privacy rule).

- Per-record annotations are append-only and versioned per facet, so a new
  question costs one backfill of one facet, not a re-read of the corpus.
- Themes (later) cluster records by recurrence key and link them to backlog
  items and slices; fixed/open state lives there.

## Relations

- SPEC-028: records are immutable with registered facets and no metadata bag,
  so annotations live beside them, not in them.
- SL-274: its derived corroboration count needs a "subject" grouping key. The
  ledger's `recurrence_key` and themes are a model-derived candidate for that
  key; compare before SL-274's design settles it.

## Status (2026-12-03)

- Ingest, per-facet annotation, and the sqlite query cache are built
  (`scripts/obs_ledger.py`, tests in `scripts/test_obs_ledger.py`).
- Vocabulary v1 was reviewed by the maintainer: `surface`, `symptom`,
  `fix_locus`, `cost`, `impact`, `conditions`, `recurrence_key`, `restatement`,
  `tags`.
- The full corpus is annotated: 1,171 of 1,173 active records, about $1.15 on
  pi deepseek-flash.
- Theme pass done for the 10 Doctrine surfaces (`host` and `project` not
  themed): 191 themes in `research/observation-ledger/themes.toml`, 780 records.
  Themes of 3+ records were linked and status-checked: 58 tracked, 16 fixed,
  30 open with no backlog item, 7 open although a linked fix landed. About
  $0.41 on pi. Ranked report: `research/observation-ledger/reports/2026-12-03-themes.md`.
- Incremental by construction: `pending`, `themes pending` and
  `themes link-pending` each select only new or changed work. The annotator's
  reuse list is now the theme catalogue plus recurring keys, so it no longer
  grows with every record.
- Filed from the pass: IMP-529 (records carry no Doctrine version, so a
  client repo on an old binary looks like a regression) and ISS-534 (slice
  scaffold teaches a link label the CLI rejects).
- Triage done (2026-12-03), maintainer decided each batch:
  - A, CLI defects: filed ISS-535..542, IMP-530, IMP-531; merged into
    IMP-512, IMP-517, ISS-358; boot-snapshot theme fixed in SL-267.
  - B, planning and practice classes: filed IMP-532..535; merged into IMP-510
    and IMP-324; left open `memory-claim-exceeds-measurement`,
    `plan-phase-row-lacks-reading-list`, and `pi-run-request-ceiling-unsignalled`
    (quotient tracks it: its IMP-015 and IDE-010/SL-006).
  - C, recurrences: 4 marked fixed (stale client binaries or deliberate
    design), `plan-vt-test-file-placement-unvalidated` re-pointed to IMP-438,
    filed ISS-543 (install dry-run, incomplete SL-281 fix) and IMP-536
    (memory validate checks cited paths).
  - Report now: 3 unlinked (the deliberate leaves), 0 recurred, 21 fixed.
- Sizing done: agent estimates on 74 items, agent values on 52 (commits
  `1532327e4`, `02351eab9`).
- Elicitation batch 1 (maintainer): 3 value comparisons, RSK-232 value 2.5,
  human estimates for ISS-515 and IMP-431; IMP-356 revised 4.0 -> 3.0 (agent
  number after maintainer said "maybe a bit high").
- Elicitation paused: the priority surfaces are not yet trustworthy. Filed
  ISS-544 (agent estimate divides the score but is never shown), ISS-545
  (`references --role originates_from` gives the origin optionality, so
  IMP-528 ranks first), ISS-546 (elicit probes terminal items).

## Next

- ISS-544 fixed (`e40d2dc81`, parallel session) and ISS-545 fixed
  (`3d71effde`). ISS-546 and ISS-547 (a human comparison with no anchor drops
  agent values to the 1.0 gauge) are scoped as SL-288. Resume
  `compare elicit` once SL-288 lands. Pending maintainer answer: a value for
  IMP-431 to anchor its component with IMP-430.
- Optionally theme `host` and `project`, and link-check the 80 two-record themes.
- Re-run the report as new observations land; IMP-529 (version facet) would
  settle the stale-binary inferences made in batch C.
