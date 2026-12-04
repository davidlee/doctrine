# REV REV-077 — Gauge below value prior; elicit band rules

Revision — a pending revise-intent against authored governance/spec
truth. The structured `[[change]]` payload lives in the sister `revision-NNN.toml`;
this prose companion carries the rationale and the free-text before/after excerpts
for prose-body section edits.

## Rationale

SL-288 (design sec-5, DEC-423) carries every governance change it needs in
this one revision. Two changes:

1. **Value ladder order (DEC-422).** A component with human order evidence
   but no pin or human anchor takes the gauge spread around `DEFAULT_VALUE`.
   Today that gauge placement outranks an agent prior, so the agent value is
   silently discarded (ISS-547). The gauge is an anchor-free placeholder, not
   evidence of magnitude, and the estimate ladder already ranks it below its
   priors. The new order, stated once and copied verbatim into each target:

   > pin > human claim > comparison projection (`Authored`/`Projected`) > agent
   > claim > migrated claim > gauge > default

   Agent magnitudes still never enter the `AnchorMap` or the projection:
   REV-024's anti-laundering text is kept word for word. The legacy `[value]`
   facet rung is dropped from every statement of the order; its retirement
   trigger fired under REV-026 and the code no longer has the rung.

2. **Elicit requirement (ISS-546).** A new SPEC-024 requirement states what
   `compare elicit` offers and how it reports its state (change row
   `introduce FR-005`, text below).

**Approval gates** SL-288 PHASE-02 onward. **Application** is `/reconcile`'s
step at close, so canon text lands with the code.

**Superseded historical statements of the old order.** RFC-020, REV-024, and
the SL-220 and SL-222 slices state the old order (gauge inside projection,
above the agent prior; unmigrated facet rung present). They are historical
records. This revision supersedes them on this point and adds no change row
against them.

**Superseded rule from SL-217.** SL-217 design rule D15 had two parts. Its
precedence rule ("any entries ⇒ `candidates`") is superseded by the yield
rule in the new requirement. Its stability scope ("internal order among
current top-K members, not membership") is kept and narrowed to the
evidence-bounded value_dim order, with scored values named as a separate
order. SL-217 is closed; its design is not edited.

Scope of the staged delta: four `modify` rows (ADR-015 primary, SPEC-024,
REQ-344, PRD-011) and one `introduce` row (SPEC-024 FR-005). All are
hand-edits at apply; `doctrine boot` after landing.

### Change row — modify ADR-015 (primary)

**Edit 1.1 — §1 › *Value-source resolution*: the ladder.**

Before:

> ### Value-source resolution (REV-024, RFC-020)
>
> The `value` input to `value_dim` resolves per item by the epistemic
> authority ladder, first hit wins:
>
> 1. **Anchored claim** — the resolved pin- or human-tier anchor claim from
>    the comparison ledger (`value pin` / `value set --rater human`). Wins
>    outright and additionally acts as a point anchor in the comparison
>    constraint layer, propagating bounds to items compared against it.
>    Pin outranks human claim within the tier resolution.
> 2. **Comparison projection** — items with comparison evidence but no
>    anchored claim take the deterministic point projection within their
>    derived bounds (RFC-019 constraint layer). Anchors feeding the
>    constraint layer come from pin/human tiers only — agent-tier magnitudes
>    never shape projection (anti-laundering, RFC-020).
> 3. **Agent-tier claim** — an attributed agent claim resolves as a prior
>    below projection: a number, not an answer.
> 4. **Migrated-tier claim** — an unattributed magnitude imported from a
>    retired `[value]` facet (rater = migrated, observed-at only); ranks
>    below attributed agent claims.
> 5. **Unmigrated `[value]` facet** *(transitional)* — consulted only when
>    zero claim rows exist for the item; presence fires an `UnmigratedFacet`
>    finding. This rung deletes when both domains have migrated (RFC-020
>    Phase 2 exit criterion).
> 6. **Default** — `DEFAULT_VALUE = 1.0`.

After:

> ### Value-source resolution (REV-024, REV-077, RFC-020)
>
> The `value` input to `value_dim` resolves per item by the epistemic
> authority ladder, first hit wins:
>
> pin > human claim > comparison projection (`Authored`/`Projected`) > agent
> claim > migrated claim > gauge > default
>
> 1. **Anchored claim** — the resolved pin- or human-tier anchor claim from
>    the comparison ledger (`value pin` / `value set --rater human`). Wins
>    outright and additionally acts as a point anchor in the comparison
>    constraint layer, propagating bounds to items compared against it.
>    Pin outranks human claim within the tier resolution.
> 2. **Comparison projection** (`Authored`/`Projected` provenance) — items
>    with comparison evidence in an anchored component, but no anchored claim
>    of their own, take the deterministic point projection within their
>    derived bounds (RFC-019 constraint layer). Anchors feeding the
>    constraint layer come from pin/human tiers only — agent-tier magnitudes
>    never shape projection (anti-laundering, RFC-020).
> 3. **Agent-tier claim** — an attributed agent claim resolves as a prior
>    below projection: a number, not an answer.
> 4. **Migrated-tier claim** — an unattributed magnitude imported from a
>    retired `[value]` facet (rater = migrated, observed-at only); ranks
>    below attributed agent claims.
> 5. **Gauge** — a component with comparison evidence but no anchor at all
>    takes a conventional gauge spread around `DEFAULT_VALUE`. The gauge is
>    an anchor-free placeholder, not evidence of magnitude, so it ranks below
>    every prior, as the estimate ladder already ranks it (DEC-422).
> 6. **Default** — `DEFAULT_VALUE = 1.0`.

The paragraph that follows the list ("Same-tier conflict never resolves
silently: …") is unchanged.

**Edit 1.2 — §4 Config contract › durable-domains list, value bullet.**

Before:

> - value-source resolution order (pin > human claim > projection > agent
>   claim > migrated claim > unmigrated facet (transitional) > default) is
>   fixed policy, not a knob; claim resolution and projection are
>   deterministic given (ledger, config); conflict and contradiction
>   surfacing cannot be suppressed by configuration;

After:

> - value-source resolution order (pin > human claim > comparison projection
>   (`Authored`/`Projected`) > agent claim > migrated claim > gauge > default)
>   is fixed policy, not a knob; claim resolution and projection are
>   deterministic given (ledger, config); conflict and contradiction
>   surfacing cannot be suppressed by configuration;

The rest of the bullet (`demote_agent_evidence`) is unchanged.

**Edit 1.3 — §5 Sort and explain contract › `explain` bullet.**

Before:

> - `explain` exposes the score breakdown: base, value dimension, risk dimension,
>   recursive leverage, one-hop optionality, and total. The value line labels its
>   source and, when projected, the bounds and evidence weight — e.g.
>   `value: 6.2 (projected, bounds (3.2, 9.1), 9 judgements)` vs
>   `value: 8.0 (authored)`.

After:

> - `explain` exposes the score breakdown: base, value dimension, risk dimension,
>   recursive leverage, one-hop optionality, and total. The value line labels its
>   source and, when projected, the bounds and evidence weight — e.g.
>   `value: 6.2 (projected, bounds (3.2, 9.1), 9 judgements)` vs
>   `value: 8.0 (authored)`. When the value comes from the gauge, the line names
>   the gauge source, its judgement count and the calibration hint — e.g.
>   `value 1.0 — gauge · ordered by 3 judgements, no anchor in component · set a
>   value on any member to calibrate`. The gauge appears only when the item has
>   no prior; an item with an agent or migrated prior shows that claim instead.

**Edit 1.4 — §1 › absent-data bullets, the absent-value bullet (added at
reconcile, RV-438 F-3).**

Before:

> with comparison evidence (RFC-019), absent authored value
> resolves through projection first (see *Value-source resolution*), and
> projection's unanchored fallback reproduces this same default;

After:

> with comparison evidence (RFC-019), absent authored value
> resolves through the *Value-source resolution* ladder; an anchor-free
> component's gauge spread centres on this same default and ranks below any
> agent or migrated prior;

### Change row — modify SPEC-024

**Edit 2.1 — Responsibilities (`spec-024.toml` `responsibilities`, the seam
line; the `.md` mirrors the list).**

Before:

> Feed `priority::graph` through one seam: `effective_raw_value`'s ladder
> (anchored claim > projection > agent prior > migrated prior > legacy facet >
> default) and the estimate-domain cost feed, from a single `load_pipeline`
> call per graph build.

After:

> Feed `priority::graph` through one seam: `effective_raw_value`'s ladder
> (pin > human claim > comparison projection (`Authored`/`Projected`) > agent
> claim > migrated claim > gauge > default) and the estimate-domain cost feed,
> from one ledger read (`load_comparison_pipeline`) per graph build.

(The `load_pipeline` → `load_comparison_pipeline` change was added at
reconcile, RV-438 F-2: SL-288 PHASE-06 deleted `comparison::load_pipeline`.)

**Edit 2.2 — "The value derivation and the seam into the priority graph",
first two sentences.**

Before:

> `priority::graph::effective_raw_value` is the single definition of an
> entity's value for scoring: an anchored claim (Pin/Human tier) wins
> outright; else the comparison projection (Projected or its Gauge
> sub-tier); else an agent-tier prior, then a migrated-tier prior; else
> the legacy `[value]` facet (transitional, consulted only when zero
> unlensed claim rows exist); else `DEFAULT_VALUE` for a value-bearing
> kind. This is the RFC-020 T3 ladder realised in code — the flip that
> matters: agent-authored magnitudes sit as priors *below* the comparison
> projection rather than as anchors above it.

After:

> `priority::graph::effective_raw_value` is the single definition of an
> entity's value for scoring. It reads the ladder
> pin > human claim > comparison projection (`Authored`/`Projected`) > agent
> claim > migrated claim > gauge > default:
> an anchored claim (Pin/Human tier) wins outright; else the comparison
> projection with `Authored` or `Projected` provenance; else an agent-tier
> prior, then a migrated-tier prior; else the gauge placement of an
> anchor-free component; else `DEFAULT_VALUE` for a value-bearing kind. One
> pure classifier (`value_rung`) chooses the rung for both scoring and the
> value reason. This is the RFC-020 T3 ladder realised in code, as amended by
> DEC-422: agent-authored magnitudes sit as priors *below* the anchored
> projection rather than as anchors above it, and the gauge, a placeholder
> rather than evidence, sits below the priors.

The rest of the section is unchanged apart from Edit 2.3.

**Edit 2.3 — deleted `load_pipeline` named in three prose passages (added at
reconcile, RV-438 F-2).** SL-288 PHASE-06 deleted `comparison::load_pipeline`;
`priority::graph::load_comparison_pipeline` is now `comparison::load_sessions`
plus the disk-free `priority::graph::pipeline_from_scan`, which calls
`store::pipeline_from_sessions`.

- *The evidence model*: "wired by `store::load_pipeline`" → "wired by
  `store::pipeline_from_sessions`, reached through
  `priority::graph::pipeline_from_scan`".
- *The value derivation …*: "calls `comparison::load_pipeline` exactly once
  per build" → "calls `load_comparison_pipeline` (`comparison::load_sessions`
  + `pipeline_from_scan`) exactly once per build".
- *Behaviour preservation*: "(`load_pipeline` short-circuits to an empty
  pipeline)" → "(`pipeline_from_sessions` short-circuits to an empty
  pipeline)".

### Change row — modify REQ-344

**Edit 3.1 — description.**

Before:

> The engine resolves competing absolute value claims through a derived
> authority ladder, pin, human, comparison projection, agent, migrated,
> default, rather than treating every authored magnitude as equally
> constitutional.

After:

> The engine resolves competing absolute value claims through a derived
> authority ladder, pin > human claim > comparison projection
> (`Authored`/`Projected`) > agent claim > migrated claim > gauge > default,
> rather than treating every authored magnitude as equally constitutional.

**Edit 3.2 — the acceptance criterion naming the ladder.**

Before:

> `priority::graph::effective_raw_value` consumes the ladder in order —
> anchored claim, then comparison projection, then agent prior, then migrated
> prior, then the legacy `[value]` facet, then `DEFAULT_VALUE` — as the
> single definition of an entity's scoring value.

After:

> `priority::graph::effective_raw_value` consumes the ladder in order —
> pin > human claim > comparison projection (`Authored`/`Projected`) > agent
> claim > migrated claim > gauge > default — as the single definition of an
> entity's scoring value.

The other criteria are unchanged: the claim-tier order
(`Migrated < Agent < Human < Pin`), the rule that only `Human`/`Pin` claims
route into the `AnchorMap`, the operator-gated `value pin` path, and the
same-tier conflict finding.

### Change row — modify PRD-011

**Edit 4.1 — "Descent note — value-source resolution", the ladder
parenthetical.**

Before:

> resolved through the
> ADR-015 T3 epistemic authority ladder (pin > human claim > comparison
> projection > agent claim > migrated claim > transitional unmigrated facet >
> default; REV-024).

After:

> resolved through the
> ADR-015 T3 epistemic authority ladder (pin > human claim > comparison
> projection (`Authored`/`Projected`) > agent claim > migrated claim > gauge >
> default; REV-024, REV-077).

### Change row — introduce SPEC-024 FR-005 (new requirement)

Title: *Elicit band and queue state*.

Statement: the elicit queue draws its band from the set `next` ranks, never
offers a terminal item as a comparison or sizing subject or target, nor a
non-promoted terminal item as a conflict subject, reports `candidates` only on positive yield, scopes
`stable` to the evidence-bounded value_dim order, and discloses pending
conflicts and sizing debt beside its state.

Acceptance criteria:

- The elicit band is drawn from the set `next` ranks (actionable, not
  promoted), ordered by score.
- No elicitation source offers a terminal item as a comparison or sizing
  subject, or as a target. Anchor-review and claim-reprobe questions skip
  terminal subjects, except promoted items: a promoted item keeps its
  conflict questions, because its evidence still bounds live items
  (DEC-425). Terminal evidence stays available for inference.
- The queue reports `candidates` only when a comparison or anchor-review
  entry has positive guaranteed yield. Otherwise it reports `stalled` or
  `stable` by pool determinacy.
- `stable` and yield refer to the evidence-bounded value_dim order: the
  value_dim order under current multipliers and costs, over the values the
  active comparison evidence admits. They do not refer to scored point
  values.
- Pending human conflicts and sizing debt are disclosed beside the state.

### Deliberately untouched

- Estimate-source resolution (ADR-015, REV-026): already ranks the gauge
  below its priors.
- The claim-tier order, the Pin/Human anchor gate and anti-laundering
  (REV-024).
- RFC-020, REV-024, SL-217, SL-220, SL-222: historical; superseded on the
  points above, not edited.

## Reconcile narrative

Amended at SL-288 `/reconcile` from the RV-438 audit brief; the user
re-approved the amended text on 2026-12-04 (reply "option 1 appproved").

- [RV-438 F-1]: FR-005 said no elicitation source offers a terminal item.
  Design sec-4 / C-16 and the landed code keep conflict questions for
  promoted (terminal) items; the user ruled the code correct (DEC-425,
  accepted). Statement and second criterion narrowed to promoted-only.
- [RV-438 F-2]: SPEC-024 named `comparison::load_pipeline`, deleted in
  SL-288 PHASE-06. Edit 2.1's After text corrected; Edit 2.3 added.
- [RV-438 F-3]: ADR-015 §1's absent-value bullet described projection's
  unanchored fallback as the default path; under the new ladder the gauge
  ranks below priors. Edit 1.4 added.
