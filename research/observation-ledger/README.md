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
        │  theme pass (later)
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

## Privacy rule

`sources.toml` marks each repo `public` or `private`.

- Verbatim record text is never committed here; it lives only in `.cache/`.
- Committed annotations are closed-vocabulary facets, a recurrence key, free
  tags, and a one-sentence restatement.
- For `private` records, the restatement and tags describe Doctrine behaviour
  only and name no project domain detail. Repo names may appear.

## Workflow

```sh
python3 scripts/obs_ledger.py ingest
python3 scripts/obs_ledger.py stats
python3 scripts/obs_ledger.py pending --out <scratch>/batches
#   annotate each batch (pi, judgement profile); pass the existing
#   recurrence keys so the annotator reuses them
python3 scripts/obs_ledger.py merge <scratch>/out-000.jsonl --annotator <model>
python3 scripts/obs_ledger.py db
python3 scripts/test_obs_ledger.py
```

Annotator output is one JSON object per line:
`{"uid": …, "content_hash": …, "facets": {<facet>: <value>, …}}`.
`merge` rejects rows with unknown facets, values outside the vocabulary, or a
stale `content_hash`.
