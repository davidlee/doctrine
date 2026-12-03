# ISS-541: knowledge edit takes the id in different positions for body and facet edits

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

`doctrine knowledge edit` takes the id before the facet for body edits
(`knowledge edit <ID> --body`) but after the facet subverb for facet edits
(`knowledge edit decision <ID>`). A misplaced id is swallowed by the parent's
optional `[ID]` slot, and the refusal ("missing id") names no cause.

## Evidence

3 records, doctrine and oubliette, 2026-09-27 to 2026-10-23. `--help`
(2026-12-03) still shows the split grammar.

## Fix sketch

One id position for every edit form; at minimum, a refusal that says the id
was seen in the parent slot.

Origin: IMP-528 theme `knowledge-edit-id-position-inconsistent`.
