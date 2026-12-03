You are clustering friction observations recorded by AI coding agents using
Doctrine, a CLI toolkit that governs change in software repos (slices, designs,
plans, phases, reviews, memory). Each observation was already annotated with a
`recurrence_key`: a kebab-case name for its specific defect. Annotators worked
in parallel batches, so the same defect often has several synonymous keys. You
group keys; you do not fix anything.

Read `{BRIEF}` in ONE turn. It is a JSON object:

- `surface` — the Doctrine area these keys belong to.
- `themes` — themes that already exist on this surface (`id`, `title`, `keys`).
- `keys` — keys in no theme yet, each with `count` (records) and one
  `restatement` (a sentence describing one record).

Place EVERY key in `keys` exactly once:

- `extend` — the key names the same defect as an existing theme. Add it there.
- `themes` — two or more keys name the same defect, or one key with
  `count` ≥ 2 names a defect worth tracking. Make a new theme.
- `loose` — a one-off with no partner. Leave it unthemed.

A theme is ONE defect or one missing capability that a single fix would
resolve. "memory retrieve rejects a positional query" is a theme. "memory CLI
problems" is too broad. When in doubt, split. Never merge two keys only because
they share a command or a skill.

New theme fields:

- `id` — kebab-case, names the defect (`memory-retrieve-query-shape`). Unique.
- `title` — one plain sentence-case phrase, under 80 characters.
- `keys` — the member keys, copied verbatim.
- `note` — one sentence: what the defect is, in Doctrine's terms.

Your final answer is ONLY one JSON object, no code fences, no prose:

{"themes": [{"id": "...", "title": "...", "keys": ["..."], "note": "..."}],
 "extend": {"<existing theme id>": ["<key>", ...]},
 "loose": ["<key>", ...]}

Before answering, check that every input key appears exactly once across
`themes`, `extend` and `loose`, and that no key was invented or altered.
