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

`unlink` has the same fault (reproduced): with `HYP-2` stored,
`unlink EVD-004 supports HYP-002` prints `not linked` and leaves the row.

## Scope

Only the two shells in `src/commands/relation.rs`: `run_link` and `run_unlink`.
`supersede`, `needs` and the design run already store the canonical id (first two
reproduced, the last by reading). Both shells have an early memory-source branch
that also passes the target through as typed (by reading).

`parse_resolvable_ref` also accepts a bare number that matches one entity, so
`link … 31` should store `31` (by reading, not reproduced).

No `.toml` in this corpus stores a prefixed target with one or two digits
(checked 2026-12-30), so nothing here needs migrating. Client repos may have some.

## Fix

Keep accepting short ids (`SL-188` made id input lenient on purpose). Have the
shells store, match and print the canonical form, using `kinds::canonical_id`.

- Free-text targets (`drift`, `contextualizes`) must stay exactly as typed.
- `unlink` must still work on a target that no longer resolves, so it cannot
  require the entity to exist.
- `unlink` must be able to remove a short-form row already stored, given either
  form.
- `link` against an existing short-form row must report `already linked`.

Whether `validate` should also report such rows is `ISS-554`.

## Done (2026-12-30)

`link` and `unlink` store, match and print the canonical id, for numbered and memory
sources. A bare number was reproduced too: it was stored as `4`, which never resolved.

- `unlink` removes every stored spelling of the edge, and works on a deleted target.
- `needs`/`after` removal and these verbs share one helper, `kinds::canonicalise_target`.
- Known bound: if a stored bare number later matches several entities, `unlink` finds it
  only when given the same bare number.
