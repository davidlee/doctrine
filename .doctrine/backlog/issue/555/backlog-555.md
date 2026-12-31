# ISS-555: coverage record cannot set touched_paths, so verified evidence always reads stale

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

`doctrine coverage record` always stores an empty `touched_paths` and has no option to set
it. Evidence without paths can never read as verified, so a requirement still shows
`observed = stale` straight after its check passes. The mode makes no difference: `VT`, `VA`
and `VH` all behave this way.

Found with 0.49.0 in a client project, where it blocks recording evidence for its
requirements. Source read at `04b4e4bd2`.

## Cause

1. The `record` command passes `touched_paths: Vec::new()` (`src/coverage_store.rs:381`).
2. `commits_touching` returns `None` for an empty path list, before it asks git anything
   (`src/git.rs:2656`).
3. `None` becomes `IsStale::Unknown`, which is not fresh, so `any_fresh_verified` is false.
4. `observed_state` has no value for unknown and falls through to `Stale`
   (`src/coverage_view.rs`).

`SL-057`'s design missed step 2. Its `OQ-5` says that `verify` stamps the anchor at `HEAD`, so
evidence is fresh immediately afterwards and paths are optional for a `VT`. With no paths,
the anchor is never compared.

`SL-265`'s notes record the same fault and workaround (observation
`01a0d84a-4ba8-7632-afb4-5c49299929ed`).

## Reproduction

Run in a scratch clone of the client project, with a requirement whose status is `pending`:

```
doctrine coverage record --slice 007 --requirement REQ-033 --change SL-007 \
  --mode VT --command echo --command OK \
  --matcher-source stdout --matcher-pattern OK
doctrine coverage verify 007        # planned→verified
doctrine coverage show REQ-033      # observed: stale, verdict: Indeterminate
```

Then, on the same entry:

| step | `observed` |
|---|---|
| add `touched_paths = ["<a tracked file>"]` to `coverage.toml` by hand | `verified` |
| commit a change to that file | `stale` |
| `doctrine coverage verify 007` | `verified` |

So the design works once an entry has paths. Only the way to give it them is missing.

## Proposed fix

- **An option on `record`**, for example `--touches <PATH>`, repeatable. For a `VT`, `record`
  could require it, or warn when it is absent.
- **Show unknown as unknown.** `stale` tells the reader to repeat the check, which cannot help
  here. A separate `unknown` value would point at the missing paths.

To decide: whether a `VT` with no paths should read as fresh when its anchor is `HEAD`, as
`SL-057`'s `OQ-5` expected. That would need no paths, but any later commit would then expire
the evidence.

## Workaround

Add `touched_paths` to the entry in `coverage.toml` by hand.
