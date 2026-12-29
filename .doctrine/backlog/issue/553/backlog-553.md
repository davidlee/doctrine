# ISS-553: link stores short ids as typed and duplicates edges

## Problem

`link` accepts a short id and stores it as typed. Readers resolve it, but the
duplicate check compares strings, so one edge can be stored twice.

Reproduced on 0.48.3 in a disposable project:

```
$ doctrine link EVD-002 supports HYP-1
linked: EVD-002 supports HYP-1
$ doctrine link EVD-002 supports HYP-001
linked: EVD-002 supports HYP-001        # expected: already linked
$ doctrine relation list --target HYP-001
EVD-002 │ supports │ HYP-001 │ resolved
EVD-002 │ supports │ HYP-001 │ resolved
```

`doctrine validate` reported the corpus clean with the short form stored.

By reading, not tested: `unlink` matches the target string too, so removing one
form leaves the other.

## Fix

Keep accepting short ids (`SL-188` made id input lenient on purpose). Resolve the
target to its canonical form before `append_edge` and `remove_edge`
(`src/relation.rs`), and print the canonical form.

Check that `unlink` can still remove short-form rows already stored.
