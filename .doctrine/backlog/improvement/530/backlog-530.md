# IMP-530: Text-only design amendments should not stale structural acts

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

Rewording a design node's text, or adding a governance edge, re-digests the
design graph and marks previously passed acts stale (graph-reviewed,
blocking-set-declared, a user's confirmed governance act). Neither change
invalidates what those acts attested, so the user is re-asked and the review
repeated.

## Evidence

3 records, doctrine and satan, 2026-08-10 to 2026-10-20; one `rework`.
SL-272 / DEC-335 made the reword emit a change row; they do not narrow the
invalidation.

## Direction

Each act's digest should cover only what the act attests (structure for
structural acts). Additive edges should not stale an act that confirmed a
subset. Design question: route through `/slice` when taken.

Origin: IMP-528 theme `text-amendment-stales-structural-acts`.
