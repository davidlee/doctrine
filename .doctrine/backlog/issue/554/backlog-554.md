# ISS-554: validate passes relation targets that do not resolve by shape

## Problem

`doctrine validate` reports the corpus clean when a validated label stores a target
that is not a prefixed id. Reproduced on 0.49.0 in a disposable project, with this row
in `SL-001`:

```
[[relation]]
label = "related"
target = "4"
```

`validate` prints `corpus clean`. `inspect SL-001` lists `4` under `danglers`, and
`relation list` gives its state as `free_text`.

`validate` is also silent on a short-form target (`SL-4`) and on two rows that name the
same edge (`SL-4` and `SL-004`).

## Scope

`link` no longer writes these rows (`ISS-553`). They can remain in a corpus written by
an older binary, or be authored by hand.

Free-text labels (`drift`, `decision_ref`, `contextualizes`) are legal as they stand and
must not be reported.

Open: whether `validate` should only report these rows or also offer a repair.
