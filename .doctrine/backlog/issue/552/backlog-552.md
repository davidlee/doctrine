# ISS-552: knowledge settle records today when the decision was earlier

## Problem

`doctrine knowledge settle` writes today's date to `<state>_on` and takes no date.
When a person decided earlier, the stored date is wrong until a second command
corrects it: `doctrine knowledge edit question QUE-NNN --answered-on YYYY-MM-DD`.
The settle help says the date is "never taken from the caller", but neither it
nor the success line names that correction.

Second defect, same field: the `--…-on` flags claim `YYYY-MM-DD` but accept any
string. `--answered-on garbage` is stored, and `doctrine validate` reports the
corpus clean (reproduced on 0.48.3).

## Evidence

In an external agent trial (2026-12-30, 0.48.3), 2 of 2 agents given a backdated
decision and only the CLI left today's date in `answered_on` and reported that
the real date could not be stored. Agents given a one-page rule table that lists
the field got it right (2 of 2). Small sample: it shows a mechanism, not a rate.

## Decided

`DEC-426` (David, 2026-12-30): add `--on YYYY-MM-DD`, default today. It amends the
consequence of `DEC-178` that settle "takes the actor and the outcome text but
never a date". `updated` still records when the command ran.

Also validate the date on every `_on` flag, `--on` included.

## Code

`run_settle` and `facet_fields` in `src/knowledge.rs`.

## Done (2026-12-30)

`settle --on YYYY-MM-DD`, default today (UTC). Date fields are now their own shape
(`FieldShape::Date`), so `settle`, `knowledge edit` and `design apply` all refuse a
value that is not a real date. Reads stay tolerant. No stored date in this corpus
was malformed.
