# ISS-534: Slice scaffold teaches a link label the CLI rejects

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## Context

`install/templates/slice.toml:18` teaches `doctrine link SL-NNN specs SPEC-NNN`,
but `specs` is not a relation label: `src/relation.rs:3001` asserts
`RelationLabel::from_name("specs")` is none. Agents copy the example, get a
refusal, and work out the right label by trial. SL-058 (done 2026-06-13) fixed
stale scaffolds earlier; this example survived it or came back.

Evidence: the IMP-528 observation ledger, themes
`scaffold-link-examples-teach-rejected-relation-form` (3 records) and
`slice-link-authoring-example-not-authorable` (5 records), the newest from
2026-09-25. The backlog template's link example is worth checking too.

## Approach

Correct the example to a label the CLI accepts, and add a test that every
`doctrine link` example in `install/templates/` parses as a valid label.
