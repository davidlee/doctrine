# IMP-540: Knowledge skill: say whose disposition settle records

## Problem

The `/knowledge` skill routes "settling" but does not say what settling asserts.
The CLI cannot check it: `--by` is free text, by design, because Doctrine does
not authenticate the user.

## Proposed text (plugins/doctrine/skills/knowledge/SKILL.md)

> ## Settling
>
> Settling records a disposition someone made. `--by` names that person, not the
> agent running the command.
>
> - No decision yet, only a proposal? Leave the question open. Create a decision
>   (it starts `proposed`), link it with `references --role concerns`, and name
>   the proposer.
> - Decided earlier than today? Pass `--on` with the date of the decision.

The last line needs `--on`, which ISS-552 adds.

## Evidence

External agent trial, 2026-12-30: 4 of 4 agents already handled an undecided
proposal this way, unprompted. This makes correct behaviour explicit; it does not
fix an observed failure.

## Done (2026-12-30)

Added as § Settling in the `/knowledge` skill, with `--on` from ISS-552.
