# IMP-508: Link refusal names target kinds but not the working label

## What

When `doctrine link` refuses a label/target combination, it names the legal target kinds
but not the label (and `--role`) that *would* work for the pair the agent asked for. The
legal label+role set is discoverable only by failing, typically two refusals per link.
Scaffold comments make it worse by advertising labels the CLI rejects.

## Fix sketch

On refusal, compute and print the admissible `label [--role …]` options for the given
source kind → target kind. Related: ISS-236 (duplicated role-bearing labels in the
error), IMP-480 (RV as a target).

## Evidence

8 observations, 2026-07-29 → 2026-09-27: `01a08e09` (SL→QUE), `01a09e65`, `01a0b88b`
(backlog→RFC), `01a0d906` (scaffold names a refused label), `01a0e262`.

External agent trial, 2026-12-30, 0.48.3: 4 of 7 avoidable refusals were `related`
tried between two knowledge records. The working form is
`references --role concerns`; the refusal names `references` but not the role, and
does not say it fits this pair. IMP-539 (one-read vocabulary) is the companion fix.

## Done (2026-12-30)

A refused label, role or target kind is followed by the edges legal between the two
kinds, with their meanings, and the owning command where it is not `link`. The list is
`doctrine vocabulary <KIND> --to <KIND>`'s own lookup, so there is no second rule table.

- It is left out when `link` could write that label and role (say, only `--degree` was
  wrong), and when either ref does not resolve.
- `unlink` does not print it.
- The slice template advertised the refused label `specs`; it now shows
  `references SPEC-NNN --role implements`, and a test holds its examples to the rules.
