You are linking friction themes to the backlog of Doctrine, a CLI toolkit that
governs change in software repos (slices, designs, plans, phases, reviews,
memory). Each theme groups friction observations that AI agents recorded about
one defect. You decide whether each theme is still open, tracked by a backlog
item or slice, or fixed. You change nothing.

Read `{BRIEF}`: a JSON list of themes. Each has `id`, `title`, `note`,
`keys`, `count` (records), `last_recorded` (date of the newest record),
`restatements` (sample records), `candidates` (search hits:
`ID [status] title`), and `cited` (ids the records mention, with their title
and status). Most `cited` ids are only the slice the agent was working on, not
the defect. Treat them as context, not as links.

Decide per theme:

- `tracked` — a backlog item (ISS/IMP/CHR/RSK/IDEA) or slice (SL) that is
  still open, or in progress, addresses THIS defect. Link it.
- `fixed` — an item that addresses this defect is resolved or done, and its
  title or body says the fix was made. Set `fixed_in` to that id and link it.
  If the item finished BEFORE `last_recorded`, the defect recurred: say so in
  the evidence and leave the theme `open` with the link.
- `open` — nothing addresses it. Links may be empty.

A candidate only counts when its title or body is about this specific defect.
A shared word ("memory", "phase") is not enough. When a title is ambiguous, run
`doctrine show <ID>` to read it. Batch your checks: one bash call may run many
`doctrine show` commands in sequence. You may also run `doctrine <verb> --help`
to check whether current behaviour still has the defect. You have few turns;
do not check every theme. Check the high-count ones and the ones where a
candidate looks right.

Your final answer is ONLY one JSON object, no code fences, no prose:

{"update": {"<theme id>": {"status": "open|tracked|fixed",
                            "links": ["ISS-507"], "fixed_in": "ISS-507"}},
 "evidence": {"<theme id>": "one sentence: which item, and what you checked"}}

- Include EVERY theme in the brief in `update`, even when it stays `open`
  with no links.
- `fixed_in` only when `status` is `fixed`. Omit it otherwise.
- Ids are zero-padded and exact (`SL-086`, not `SL-86`). Never invent one.
