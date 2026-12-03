# ISS-536: Plan loader accepts unknown keys; a commented phase header folds into requirements

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

The plan loader (`src/plan.rs`, `Plan`/`PlanPhase`) is `#[serde(default)]`
throughout and never denies unknown fields. A commented-out `[[phase]]` header
leaves that phase's keys under the preceding table (`[requirements]`). The
plan then parses clean: `validate` passes, `slice phases` reports
"Phases up to date" and materialises no sheet for the lost phase.

## Evidence

6 records, 3 repos (doctrine, oubliette, deck_of_dwarf), 2026-09-27 to
2026-11-10; 2 `rework`.

## Fix sketch

Reject unknown keys in the plan loader (`deny_unknown_fields` or the contract
walk of DEC-252), so a stranded phase is a load error naming the keys. Same
class as IMP-384 (`doctrine.toml`), without that item's ownership question.

Origin: IMP-528 theme `plan-toml-load-silently-drops-a-phase`.
