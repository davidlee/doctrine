# IMP-531: slice verify-vt: phase selector and phase-qualified rows

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

`doctrine slice verify-vt` takes only a slice id. It has no `--phase`
selector, prints bare `VT-N` rows under phase headings, and its whole-slice
exit code fails on later phases whose test files do not exist yet. A worker
cannot ask for one phase's verdict.

## Evidence

3 records, doctrine and nemesis, 2026-08-05 to 2026-11-11. `--help` (2026-12-03)
confirms no selector.

## Fix sketch

Add `--phase PHASE-NN`; print phase-qualified rows (`PHASE-02/VT-3`); exit code
covers the selected phases only. Neighbours: ISS-241 / ISS-226 (attribution).

Origin: IMP-528 theme `verify-vt-lacks-phase-selector-and-qualified-rows`.
