# ISS-547: A human comparison with no anchor silently drops its component's agent values to the gauge

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

A human-rated comparison takes precedence over agent value anchors in its
component, but it carries no magnitude. When the component then holds no
human anchor, the value falls back to the gauge default (1.0). The agent
anchors are discarded rather than used to scale the component. Nothing at
`compare record` time, or in `next`, says that this happened.

## Evidence

2026-12-03: `compare record IMP-431 IMP-430 --equal --rater human`. Before,
IMP-431 had agent value 2.0 (score 2.1) and IMP-430 had 3.0. After,
`explain IMP-431` shows `value 1.0 — gauge · ordered by 1 judgements, no
anchor in component`, and the score is 0.9. Answering a question lowered both
items.

## Fix sketch

Decide the intended behaviour first:

- Let agent anchors calibrate a component that has only human order evidence
  (human order, agent scale), or
- keep the gauge, but disclose it: warn at record time ("this component has
  no human anchor; values fall to the gauge") and name it in `explain`/`next`.

Either way it is a degraded read and must be disclosed (STD-003).
