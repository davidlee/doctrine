# IMP-533: Phase-sheet prescriptions checked against the repo's build gates

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

Nothing between plan and build checks a prescribed shape against the repo's
own build gates. A sheet can therefore prescribe:

- a symbol arrangement, idiom, import style or syscall that the workspace
  deny-lints, `unsafe_code` forbid or dead-code deny reject;
- a route reachable only through a production crate edge, or a new module with
  no layering classification, leaving the ADR-001 tangle ratchet red;

and a claim "verified" on a scratch package that does not inherit the
workspace lint policy reads as settled but fails in the real tree.

## Evidence

17 records, all in this repo, 2026-07-29 to 2026-09-28: 11 (unbuildable
code), 3 rework (layering), 3 (minimal repro). No record after 09-28, so
current practice may have reduced it; recheck before taking.

## Direction

A prescription that will be compiled is compiled at plan time: the sheet's
shape is dry-built in the real workspace (not a scratch package), and the
layering gate runs on it. A new module carries its layering classification in
the sheet.

## Relation to IMP-510

IMP-510 re-runs claims that someone stated, with their derivation. This item
covers the checks nobody stated: the repo's gates. It may fold into IMP-510 at
design. Neighbour: IMP-511 (deny-unused lints and the red step).

Origin: IMP-528 themes `phase-sheet-prescribes-unbuildable-code`, `phase-sheet-ignores-layering-gate`, `minimal-repro-omits-workspace-lint-policy`.
