# IMP-539: Print the relation and record vocabulary in one read

## Problem

An agent must collect the authoring rules from per-verb help and refusals. No
command prints them together.

## Proposal

One read-only command that prints:

- every relation row: label, role, legal sources, legal targets, inbound name,
  owning verb, one-line meaning;
- every record kind: statuses, facet fields, closed values, and which states
  `settle` reaches.

Derive it from `RELATION_RULES` (`src/relation.rs`) and the `facet_fields`,
`statuses` and `settlements` tables (`src/knowledge.rs`). Do not hand-write a
second copy. Row meanings exist only as doc comments today, so they would need to
become data. Support `--json`, and a filter by source and target kind.

The command's name and home are open; `doctrine relation` is the nearest group,
but record fields do not belong to it.

## Evidence

External agent trial, 2026-12-30, 0.48.3. Outside a task that was impossible by
design, CLI-only agents had 7 refused writes in 12 runs. Agents given the same
rules in one place had none. Two of the seven were deliberate bad labels, sent
only to make the CLI list the legal ones. A prose table did as well as a formal
grammar on the one task where both were tried. Two runs per cell, one model.

## Related

`IMP-508` and `ISS-236` fix the refusal messages. They are worth doing anyway:
an agent that never reads the vocabulary still meets the refusal.

## Done (2026-12-30)

`doctrine vocabulary [KIND] [--to KIND] [--json]`, in `src/commands/vocabulary.rs`.
It also lists `needs` and `after`, which have no `RELATION_RULES` row, and shows
record supersession from the narrower matrix that `supersede` applies. Descriptions
live on the tables (`RelationRule::meaning`, `FacetFieldRow::meaning`); the
`knowledge edit` flag help now reads from there. The `link` refusal for an edge it
cannot write names the exact command.
