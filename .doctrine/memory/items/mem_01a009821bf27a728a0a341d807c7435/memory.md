`doctrine coverage record --slice N --requirement REQ-NNN --change N --mode VT`
with **no** `--alias`, `--command`, `--extra-args`, `--matcher-source` or
`--matcher-pattern` does **not** record a VT check. It records a `VA`/`VH`-shaped
attestation that merely *stores* the string `VT` in its mode field.

The mechanism, in `src/coverage_store.rs`:

- `CoverageRecordArgs::has_check` (`:289-300`) is false when every check field is
  absent, so `run_record` passes `check = None` (`:363-370`).
- `record` derives `is_vt` from `check.is_some()` (`:132-139`) — **not** from
  `--mode`. With no check it takes the attestation branch: the default
  `CoverageStatus::Verified` and today's date.
- `coverage_verify` (`:125-135`) then treats a check-less entry as backfill and
  never runs anything.

Net effect: a cell that reads as **verified VT with no test bound to it**. The
mode flag alone is a claim, not evidence.

Always supply a runnable check plus a matcher, and make the matcher a **positive
control** — one that fails if the tests never ran. A `test result: ok` pattern
does not qualify: it also matches a run in which the new checks were never
compiled. Name a specific test instead:

```
--command cargo --command test --command --test --command <target> \
--matcher-source stdout --matcher-pattern '<test_name> \.\.\. ok' --regex
```

Found by an external adversarial reviewer on `RV-360` (`F-3`) against `SL-256`'s
design, where the bad recipe had been written into both the design and the
slice's closure intent. See [[mem.signpost.doctrine.requirements]].

**Correction, 2026-09-09 (SL-256 PHASE-03).** The argv above **does not parse**.
`--command --test` makes clap read `--test` as an unexpected argument, not as
`--command`'s value:

```
error: unexpected argument '--test' found
```

Any value that itself starts with `-` must use the `=` form. The working recipe:

```
doctrine coverage record --slice N --requirement REQ-NNN --change N --mode VT \
  --touches <tracked-path> \
  --command cargo --command test --command=--test --command <target> \
  --matcher-source stdout --matcher-pattern '<test_name> \.\.\. ok' --regex
```

Verified end to end on `SL-256`/`REQ-478`: the cell records with
`command = ["cargo", "test", "--test", "e2e_design_state"]` at `status =
"planned"`, and `doctrine coverage verify <slice>` then runs the target and
transitions it `planned→verified`. The `planned→verified` transition is itself
the evidence the check ran — a cell that stays `planned`, or one that records
straight to `verified`, is the failure this memory is about.

`SL-256`'s `design.md` `sec-4` carries the same unparseable argv; that erratum is
carried to its `/reconcile` rather than edited into locked design prose.

`--touches` is required since ISS-555: a cell with no paths can never read as fresh.
