# ISS-540: slice conformance credits a broad glob and starves the exact selector

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

`doctrine slice conformance` attributes each edited path to the broadest
matching design-target selector. An exact-path selector over the same file
then reports "undelivered" forever, though its file changed.

## Evidence

3 records, doctrine and nemesis, 2026-09-24 to 2026-11-16.

## Fix sketch

Credit an edited path to every selector it matches (or to the most specific).
ISS-440 is the mirror case in `slice selector doctor`.

Origin: IMP-528 theme `conformance-glob-shadows-exact-selector`.
