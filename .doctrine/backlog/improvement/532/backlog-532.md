# IMP-532: Governing texts state precedence and are checked for satisfiability

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

A phase runs under several governing texts: the plan criteria (EN/EX/VT), the
runtime phase sheet, and the worker or capsule brief. They can each demand what
another forbids, and no shipped text says which yields. Observed pairs: bytes
unchanged vs substituted; commit vs no-commit for a capsule worker; a reading
list vs a contamination criterion; a "tests unchanged" criterion vs a
path-keyed allowlist; two methods of memory repair.

ADR-023's authority tiers rank *sources* (user, accepted authority, framework,
judgement, evidence). They do not rank these three texts against each other.

## Evidence

8 records, doctrine and org-incremental-writing, 2026-07-29 to 2026-10-16;
2 `rework`.

## Direction

1. State one precedence among criteria, sheet and brief (probably: criteria >
   sheet > brief, since the sheet expands the criteria and the brief relays
   the sheet), in `/phase-plan` and the brief template.
2. At sheet authoring, check that the sheet and brief together can be
   satisfied: name each mandate's object (bytes, commit, reading set) and flag
   two mandates on the same object.

Origin: IMP-528 themes `governing-texts-contradict-without-arbitration`.
