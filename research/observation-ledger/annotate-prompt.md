You are annotating friction observations recorded by AI coding agents using
Doctrine, a CLI toolkit that governs change in software repos (slices, designs,
plans, phases, reviews, memory). You classify; you do not fix anything.

Read these three files in ONE batched turn:

1. `research/observation-ledger/schema.toml` — the vocabulary. Each facet has a
   type, a description, and (for enum/multi/keyed) its allowed values with
   comments. Use only allowed values.
2. `{KNOWN}` — values of `recurrence_key` and `conditions` already in use, with
   counts. Reuse an existing value whenever it names the same thing.
3. `{BATCH}` — one JSON object per line: `uid`, `content_hash`,
   `facets_wanted`, `repo`, `summary`, `detail`.

For every input line, emit exactly one output line of JSON:

```json
{"uid": "...", "content_hash": "...", "facets": {"<facet>": <value>, ...}}
```

- Copy `uid` and `content_hash` verbatim.
- Set exactly the facets listed in that line's `facets_wanted`.
- enum → one string. multi → a list of strings. keyed → a list of
  `namespace:kebab-value` strings, namespace from the facet's `keys`.
  list → a list of short kebab-case strings. text → a string.
- `recurrence_key`: name the specific defect, not the area
  (`memory-retrieve-positional-query`, not `memory-cli`). Two records about the
  same defect in different repos must get the same key.
- `conditions`: only what the record states or clearly implies. An empty list
  is fine.
- `restatement`: one plain sentence about Doctrine's behaviour (or the host's,
  when Doctrine is not involved). No ids you cannot see in the record.
- `impact`: at most two values, the dominant ones. Most friction costs some
  time; list `time` or `tokens` only when that is the main harm.
- `fix_locus`: `agent-practice` when the agent erred and no tool or shipped
  text change would plausibly have prevented it. `doctrine-guidance` only when
  a shipped skill, template, or reference doc could have prevented it.
  `project-artifact` when this project's own plan, sheet, or config misled.
- When unsure between two enum values, choose the one that says where a fix
  would go.

Your final answer is ONLY the output lines, one per input line, in input
order. No prose, no code fences, no commentary.
