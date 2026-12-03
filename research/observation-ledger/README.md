# Observation ledger

Research tooling for IMP-528. It classifies friction observations from every
Doctrine repo once, keeps the result, and answers later questions by query
instead of fresh research. It is not product surface. If it earns more
consumers, the durable-core RFC's placement rule decides whether parts of it
move into the CLI.

## Layers

```text
source repos' .doctrine/observations/records/
        │  ingest (script, deterministic)
        ▼
.cache/records.jsonl          derived, gitignored, verbatim text
        │  pending → pi annotates in batches → merge (validated)
        ▼
annotations.jsonl             committed, append-only
        │  theme pass
        ▼
themes.toml                   committed, mutable: clusters ↔ backlog / slices
        │  db
        ▼
.cache/ledger.sqlite          derived, rebuilt on demand
```

- **Identity.** A record is keyed by `uid`. An annotation row is keyed by
  `(uid, content_hash)` and carries a version for each facet it sets.
- **Incremental.** `pending` lists only records whose current text lacks the
  current version of some facet. New records and bumped facets are the only
  work.
- **New question, new facet.** Add or bump a facet in `schema.toml`, then
  backfill that facet alone. Later rows override earlier rows facet by facet.
- **Time-varying state** (is it fixed? is it tracked?) belongs in themes,
  never in per-record annotations.
- **The records stay the truth.** Annotations are model interpretations with
  provenance (`annotator`, `annotated_at`). Nothing here writes to a source
  repo.

## Themes

`themes.toml` groups recurrence keys into themes. A theme is one defect, or one
class of defect, that a single fix would resolve.

- **Placement.** Every recurrence key is in exactly one theme, or on the
  `loose` list (reviewed, a one-off). `themes pending` lists the keys in
  neither, so a later pass sees only new keys.
- **State.** `status` is `open`, `tracked` (`links` names the backlog item or
  slice), or `fixed` (`fixed_in` names what fixed it). Each non-open status
  carries `status_checked`, the date someone last verified it. A fixed theme
  that gains records recorded after `status_checked` may be a regression.
- **Granularity.** The first pass (2026-12-03, pi deepseek-flash, one run per
  surface) often grouped a class of defect rather than a single defect. This
  is common on `planning`, where the shared fix is usually guidance.
  `host` and `project` were not themed.

```sh
python3 scripts/obs_ledger.py themes pending --out .cache/themes   # one brief per surface
#   cluster each brief with theme-prompt.md (pi, judgement profile)
python3 scripts/obs_ledger.py themes merge .cache/themes/out-<surface>.json --surface <surface>
python3 scripts/obs_ledger.py themes check
python3 scripts/obs_ledger.py themes link-pending --out .cache/themes      # themes to (re)check
#   briefs carry `doctrine search` candidates; link each with link-prompt.md (pi)
python3 scripts/obs_ledger.py themes merge .cache/themes/link-out/out-<surface>.json
python3 scripts/obs_ledger.py themes report --out reports/<date>-themes.md
```

Verify `fixed` verdicts and recurrences yourself before merging them. Records
carry no Doctrine version (IMP-529), so a record from a client repo after a fix
may come from an older binary.

## Privacy

The source repos hold no sensitive data (maintainer, 2026-12-03), so
annotations are committed without redaction. Verbatim record text stays in
`.cache/` only because it is derived, and the source repos already hold it.

## Workflow

```sh
python3 scripts/obs_ledger.py ingest
python3 scripts/obs_ledger.py stats
python3 scripts/obs_ledger.py pending --out <scratch>/batches
#   annotate each batch (pi, judgement profile); pass known.json (themes +
#   recurring keys) so the annotator reuses existing keys
python3 scripts/obs_ledger.py merge <scratch>/out-000.jsonl --annotator <model>
python3 scripts/obs_ledger.py db
python3 scripts/test_obs_ledger.py
```

Annotator output is one JSON object per line:
`{"uid": …, "content_hash": …, "facets": {<facet>: <value>, …}}`.
`merge` rejects rows with unknown facets, values outside the vocabulary, or a
stale `content_hash`.
