# CHR-186: Backfill touched_paths on coverage entries recorded before ISS-555

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

80 of this repo's 92 coverage entries (2026-12-31) carry no `touched_paths`, so
`doctrine coverage show` reports their verified evidence as `unknown` and it can never
confirm a requirement. ISS-555 made paths mandatory for new entries only.

For each entry, choose the files its evidence stands on, then either `coverage record` it
again with `--touches` or add `touched_paths` to `coverage.toml` by hand. Recording again
re-dates a `VA`/`VH` attestation, so do that only if someone has re-checked the claim.
Run `coverage verify` afterwards for `VT` entries.

Largest groups: `SL-064` (24), `SL-101` (23), `SL-223` (10).
