# ISS-551: load_sessions drops read_dir entry errors silently

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

Source: RV-437 F-2 (Codex, SL-288 code review); first seen in RV-434 F-4.

`comparison::load_sessions` (src/comparison/store.rs ~52) does
`entries.filter_map(|e| e.ok()...)`, so an error from the `ReadDir`
iterator drops that entry silently and the ledger read reports `Ok` with a
partial session set. STD-003 (no silent skip) applies. Since SL-288,
`GaugeCheck` treats that `Ok` as a complete read and can print a clean gauge
note that a missing human anchor would have changed.

Fix: surface entry errors — either propagate (changes refusal behaviour on
the mandatory ledger-read paths; needs a decision) or return a partial-read
diagnostic that `GaugeCheck` renders as an incomplete lead. Related class:
ISS-492 (scan callers drop diagnostics).
