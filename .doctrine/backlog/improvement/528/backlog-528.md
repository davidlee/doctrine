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

## Next

- Triage the 30 checked-but-unlinked themes into backlog items (maintainer's call).
- The 7 "fix landed, records continued" themes: confirm regression or stale binary.
- Optionally theme `host` and `project`, and link-check the 80 two-record themes.
