<!-- doctrine:section sec-1 -->
## What changes

The priority surfaces (`next`, `explain`, `compare elicit`) report how much
evidence stands behind each item's value and cost. The first human
elicitation session found two places where they report it wrongly, without
saying so. STD-003 forbids that: a degraded read must be disclosed.

1. **The value ladder lets a placeholder beat real evidence.** When a set of
   items is linked by human comparisons but none of them has a human value,
   the projection spreads them around a placeholder of 1.0 (the *gauge*).
   Today the gauge outranks an agent's value estimate (the *agent prior*), so
   the agent's value is silently discarded (ISS-547). After this slice the
   gauge ranks below the agent prior, as it already does for cost. An item
   with an agent prior keeps it; an item with none takes the gauge. When a
   write leaves any item on the gauge, the write says so.
2. **The elicit queue pads itself and calls the padding work.** Its frontier
   includes closed and done items. Its state says `candidates` when every
   entry yields nothing. Its render prints empty fields (ISS-546). After this
   slice the frontier is the set `next` would rank, the state follows yield
   only, pending human conflicts are counted beside the state, and the
   sizing-probe target always names its tier.

One revision (REV) amends ADR-015 and adds a SPEC-024 requirement, so the
governed order and the code change together.

### Boundary

```mermaid
flowchart LR
  subgraph comparison["comparison (engine)"]
    claims[ClaimResolution<br/>anchored · priors]
    proj[value projection<br/>Authored · Projected · Gauge]
    comp[component_entities — new]
  end
  subgraph priority["priority (engine)"]
    ladder[value_rung — new<br/>one ladder walk]
    graph[effective_raw_value<br/>scores]
    reason[resolve_value_reason<br/>explain / show]
    elicit[elicit::assemble<br/>state · probes]
  end
  subgraph commands["commands (shell)"]
    rec[compare record · value set<br/>gauge disclosure — new]
    eli[compare elicit<br/>frontier filter · render]
  end
  claims --> ladder
  proj --> ladder
  ladder --> graph
  ladder --> reason
  comp --> rec
  reason --> rec
  graph --> eli
  eli --> elicit
```

The diagram shows which modules change and how values flow between them.
`value_rung` is the one new piece of shared logic. Both ladders that exist
today read it, so they cannot drift apart again (sec-2). The write-time
disclosure reuses `explain`'s value reason. It does not compute the ladder a
third time (sec-3).

Out of scope: priority weights, the rater-tier marker in `next` (IMP-537),
and elicitation UX beyond the frontier, state and render fixes.

<!-- doctrine:section sec-2 -->
## Value ladder

### Current behaviour

Two functions walk the value ladder, in the same order:

- `effective_raw_value` (`src/priority/graph.rs`) produces the number that
  scoring and burndown use.
- `resolve_value_reason` (`src/priority/surface.rs`) produces the reason that
  `explain`, `next` rows and `show` print.

Both use this order (ADR-015 §1, fixed by REV-024): anchored claim (pin or
human) → projection of any provenance, gauge included → prior (agent, then
migrated) → default 1.0.

The cost ladder (`est_cost`) already skips gauge projections: its feed holds
non-gauge values only. So the two domains disagree, and the value domain is
the one that discards evidence.

### Target behaviour (DEC-422)

| rung | source | change |
|---|---|---|
| 1 | anchored claim (pin, human) | — |
| 2 | projection, provenance `Authored` or `Projected` | gauge removed from this rung |
| 3 | prior (agent, then migrated) | — |
| 4 | projection, provenance `Gauge` | **new position** |
| 5 | `DEFAULT_VALUE` (value-bearing kinds only) | — |

Agent magnitudes still never enter the `AnchorMap` or the projection.
REV-024's anti-laundering rule holds. Only the read order changes.

### One ladder, two readers

The order is changed in two places today, and nothing enforces that they
agree. This slice replaces both walks with one pure classifier in
`src/priority/graph.rs`:

```rust
/// The value ladder (ADR-015 §1 as amended by SL-288's REV): first hit wins.
pub(crate) enum ValueRung<'a> {
    Anchored(&'a comparison::ResolvedClaim),
    Projected { value: f64, provenance: comparison::ValueProvenance }, // Authored | Projected
    Prior(&'a comparison::ResolvedClaim),
    Gauge { value: f64 },
}

/// `claims` is `None` for a kind whose claims are scoring-inert (the D7
/// consumption gate): such a kind reads only the projection rungs.
pub(crate) fn value_rung<'a>(
    canonical: &str,
    projection: &comparison::Projection,
    claims: Option<&'a comparison::ClaimResolution>,
) -> Option<ValueRung<'a>>;
```

- `effective_raw_value` maps a rung to its value (`operative` for a claim).
  It falls back to `DEFAULT_VALUE` for value-bearing kinds, as now.
- `resolve_value_reason` maps a rung to its `ReasonKind`. `Anchored` and
  `Prior` go to `claim_reason`, `Projected` to `ValueProjected`, and `Gauge`
  to `ValueGauge`. The rater-count and bound helpers stay where they are.

The D7 gate moves into the `Option`, so a scoring-inert kind still reads
projection, bit for bit as today. `show`'s caller passes `Some(claims)` for
every kind, because `show` renders inert claims annotated `scoring-inert`.
That matches today's behaviour.

### Invariants

- An item with a human or pin claim resolves to the claim. Unchanged.
- An item in an anchored component resolves to its projection. Unchanged.
- An item in an anchor-free component resolves to its prior if it has one,
  otherwise to the gauge. **This is the only change in behaviour.**
- Scores and the displayed reason come from the same rung (a test checks
  this, sec-7).

### Consequence to carry

In an anchor-free component, items with priors keep magnitudes the human
order evidence does not constrain. In the ISS-547 scenario, IMP-430 and
IMP-431 were judged equal by a human. They now resolve to their agent priors,
3.0 and 2.0. `explain` names each source as "agent claim". The human
`--equal` still counts in the component's rater split. It shapes no value
until someone sets a human value on a member. DEC-422 accepted this, and
DEC-424 left it silent at write time, because no member is on the gauge. It
is listed as a residual (sec-8).

<!-- doctrine:section sec-3 -->
## Gauge disclosure at write time

### Current behaviour

A write that leaves items valued by the gauge prints nothing about it. The
user finds out later, from a score that moved (ISS-547).

### Target behaviour (DEC-424)

After a value-domain write, the command names every member of the touched
comparison components whose value resolves to the gauge. It prints the
names to stderr, beside the write's normal stdout line. It prints nothing
when no member resolves to the gauge.

```text
$ doctrine compare record IMP-430 IMP-431 --equal --frame prefer-first
compare: captured IMP-430 = IMP-431 — session .doctrine/comparison/…
note: valued by the gauge (no value anchor in their comparison component): IMP-429
  set a value on any member to calibrate: doctrine value set <id> <magnitude>
```

"Resolves to the gauge" means `resolve_value_reason` returns `ValueGauge`.
That is the same ladder walk `explain` uses (sec-2), not a third copy. Under
DEC-422 an item with an agent prior is never named.

### Which writes

DEC-424 names `compare record` and `value set`. Each of the following
changes value evidence, and so each can move an item onto the gauge or off
it:

| verb | touched subjects |
|---|---|
| `compare record` (non-estimate domain) | `a`, `b` |
| `compare withdraw` (non-estimate row) | the withdrawn row's `a`, `b` |
| `value set` | the subject |
| `value pin` (set or `--retire`) | the subject |
| `value clear` | the subject |

All five call one helper. Removing evidence (withdraw, clear, `pin
--retire`) is the likeliest way to drop a component onto the gauge. Leaving
those verbs out would keep exactly the silence ISS-547 reported. The
estimate domain is excluded, because the cost ladder never reads the gauge.

### Shape

The pure core sits beside `resolve_value_reason` in `src/priority/surface.rs`:

```rust
/// Members of the subjects' value components whose value resolves to the
/// gauge, sorted and deduplicated. Pure over the loaded pipeline.
pub(crate) fn gauge_members(pipeline: &comparison::Pipeline, subjects: &[&str]) -> Vec<String>;
```

It reads the component through one new accessor in
`src/comparison/project.rs`. The accessor reuses the private `adjacency` and
`components` helpers, which the gauge spread (P8) already uses to define a
component:

```rust
/// Every entity in `entity`'s connected component of the value constraint
/// graph, `entity` included. Empty when the entity has no row evidence.
pub(crate) fn component_entities(cs: &ConstraintSet, entity: &str) -> BTreeSet<String>;
```

The shell helper `disclose_gauge(root, subjects)` lives in
`src/commands/compare.rs`, next to `record_anchor`. `facet.rs` already
calls into that module. The helper reloads the pipeline after the write,
calls `gauge_members`, and writes the note. If the reload fails, it prints a
warning naming the failure and does not hide it (STD-003). The write itself
has already succeeded, so the command still exits 0.

<!-- doctrine:section sec-4 -->
## Elicit queue

Three fixes to `compare elicit`, all for ISS-546.

### Frontier (inq-4, inq-10)

Today `build_elicit_inputs` (`src/commands/compare.rs`) ranks every scored
entity, terminal ones included, and takes the top `depth`. After this slice
it first keeps only the set `next` ranks, using the same predicate
(`src/priority/surface.rs`):

```rust
.filter(|&k| channels::actionable(&g, k) && !channels::promoted(&g, k))
```

The predicate is lifted into one named function, `channels::rankable(g, k)`.
`next` and elicit both call it, so the two cannot drift apart.

Anchor-review and claim-reprobe entries are not limited to the top K. They
read the whole comparison system, so the band filter does not reach them.
Both sources exclude a terminal subject (inq-10).
The shell passes `ElicitInputs.terminal: BTreeSet<String>`, and each source
skips a subject in that set. Blocked and promoted subjects keep their
entries: a conflict on a blocked item still needs resolving before the item
unblocks. This applies RFC-019's lifecycle rule (terminal rows go inert for
elicitation) to every source.

### State (inq-5, inq-8)

The state answers one question: does an entry that would settle part of the
order exist?

```rust
let yielding = entries.iter().any(|e| {
    matches!(e.kind, CandidateKind::Comparison | CandidateKind::AnchorReview)
        && e.guaranteed_yield > 0
});
let state = if yielding {
    QueueState::Candidates
} else if pool_has_indeterminate(&pool, &verdict) {
    QueueState::Stalled { depth }
} else {
    QueueState::Stable { depth }
};
```

Sizing probes and claim reprobes always have zero yield, so they never set
`Candidates`. They stay listed. Pending human conflicts are reported beside
the state, the same way sizing debt already is:

```rust
pub(crate) struct ElicitQueue {
    // …existing fields…
    /// Anchor-review + claim-reprobe entries: human conflicts awaiting a
    /// person, whatever their yield. Disclosed beside the state, not in it.
    pub pending_conflicts: usize,
}
```

The human render appends `· N conflicts pending` to the `state:` line when
N > 0. JSON gains `"pending_conflicts": N`, always present.

| queue | state today | state after |
|---|---|---|
| only sizing probes, pool indeterminate | candidates | stalled |
| only sizing probes, pool determined | candidates | stable (+ sizing residual) |
| zero-yield anchor review, pool determined | candidates | stable · 1 conflict pending |
| one positive-yield comparison | candidates | candidates |

### Sizing-target tier (inq-9)

`sizing_target` labels its target by looking it up in the *value* claims.
The target is always an *estimate*-anchored item (SL-222 E10), so the lookup
usually misses and the label comes out empty. After this slice:

- `SizingInputs.estimate_anchored_targets` changes from `BTreeSet<String>` to
  `BTreeMap<String, ClaimTier>`. The shell fills it from
  `pipeline.estimate_claims.anchored`.
- `SizingTarget.tier_label: String` becomes `tier: ClaimTier`. The local
  `tier_fn` closure is deleted.
- One `fn claim_tier_label(ClaimTier) -> &'static str` returns the existing
  labels (`pin`, `human claim`, `agent claim`, `migrated claim`). Both the
  probe reason text and the `size:` render line use it.

An empty label can no longer be represented. JSON is unaffected: its
`target` object carries `id` and `estimate` only.

<!-- doctrine:section sec-5 -->
## Governance

One revision (DEC-423) carries three changes. It is authored and approved
before the code that depends on it lands.

1. **ADR-015 §1, value-source resolution.** The fixed order becomes: pin >
   human claim > projection (`Authored`/`Projected`) > agent claim > migrated
   claim > gauge > default. The rationale is copied from DEC-422: the gauge
   is an anchor-free placeholder, not evidence of magnitude, and the cost
   ladder already ranks it this way. REV-024's anti-laundering text is kept
   word for word.
2. **ADR-015 §5, explain contract.** `explain` names the gauge source, gives
   its judgement count, and gives the calibration hint. The render already
   does this (`ReasonKind::ValueGauge`). This step states it as a governed
   requirement and records that the gauge now appears only when no prior
   exists.
3. **SPEC-024, new requirement: elicit frontier and state.**
   - The elicit band is drawn from the set `next` ranks: actionable and not
     promoted.
   - No elicitation source offers a terminal subject.
   - The queue reports `candidates` only when a comparison or anchor-review
     entry has positive guaranteed yield. Otherwise it reports `stalled` or
     `stable`, by pool determinacy.
   - Pending human conflicts and sizing debt are disclosed beside the state.

The revision supersedes SL-217's D15 precedence ("any entries ⇒
candidates") for the cases above. SL-217 is closed, and its design is not
edited.

<!-- doctrine:section sec-6 -->
## Code impact

| path | change |
|---|---|
| `src/priority/graph.rs` | add `ValueRung` + `value_rung`; `effective_raw_value` reads it (sec-2) |
| `src/priority/surface.rs` | `resolve_value_reason` reads `value_rung`; add `gauge_members`; `next` calls `channels::rankable` |
| `src/priority/channels.rs` | add `rankable` = `actionable && !promoted` |
| `src/comparison/project.rs` | add `component_entities` over the existing component helpers |
| `src/priority/elicit.rs` | state rule; `pending_conflicts`; terminal exclusion in anchor-review and claim-reprobe sources; `SizingInputs` tier map; `SizingTarget.tier`; `claim_tier_label` |
| `src/commands/compare.rs` | frontier filter in `build_elicit_inputs`; pass `terminal` and the tier map; render the conflict count and tier label; JSON `pending_conflicts`; `disclose_gauge`, called from `run_capture` and `run_withdraw` |
| `src/commands/facet.rs` | `run_value_set`, `run_value_pin`, `run_value_clear` call `disclose_gauge` |

Not changed: `src/comparison/claims.rs`, the projection's placement maths,
`src/priority/render.rs` (the `ValueGauge` text already names the gauge),
and priority weights.

Governance artefacts: one new REV, which amends ADR-015 and adds a SPEC-024
requirement (sec-5).

<!-- doctrine:section sec-7 -->
## Verification

Unit tests sit beside the code they cover. Test names are given as
behaviour.

**Value ladder (sec-2)**
- `gauge_member_with_agent_prior_resolves_to_prior`: the ISS-547 shape. A
  human `--equal` over two items with agent priors 2.0 and 3.0 resolves each
  item to its prior, not 1.0.
- `gauge_member_without_prior_resolves_to_gauge`
- `projected_member_outranks_prior`: an anchored component is unchanged.
- `score_and_reason_share_a_rung`: across a mixed fixture, the rung
  `effective_raw_value` used is the rung `resolve_value_reason` reports.
- `scoring_inert_kind_reads_projection_only`: the D7 gate is preserved.

**Write-time disclosure (sec-3)**
- `component_entities_spans_equal_and_strict_edges`
- `gauge_members_names_only_prior_less_members`
- `gauge_members_silent_for_anchored_component`
- Shell: `value_clear_last_anchor_discloses_gauge_members`, and
  `compare_record_estimate_domain_never_discloses`.

**Elicit (sec-4)**
- `terminal_item_never_enters_band`, and `promoted_item_never_enters_band`.
- `terminal_subject_raises_no_anchor_review_or_reprobe` (inq-10).
- `only_sizing_probes_reports_stalled_or_stable`
- `zero_yield_anchor_review_reports_stable_with_pending_conflict`: replaces
  the assertion in `anchor_review_not_k_gated_and_keeps_determined_pool_as_candidates`.
- `sizing_probe_surfaces_for_unsized_subject` keeps its probe assertions.
  Its "gates Candidates" assertion is inverted.
- `sizing_target_tier_comes_from_estimate_claims`: a target with a human
  estimate claim and no value claim renders `human claim`.
- Render: there is no `, )` and no `( backing)` in any human render fixture,
  and `pending_conflicts` is present in JSON.

**Goldens.** A golden that moves is reviewed diff by diff. The only expected
movers are items in anchor-free components that have priors.

**Live corpus (VA, by agent)**
- `compare elicit` offers no terminal item, and does not say `candidates`
  over a probe-only queue.
- `explain IMP-431` shows its agent prior, not a 1.0 gauge.

<!-- doctrine:section sec-8 -->
## Risks and residuals

- **Human order that shapes no value.** In an anchor-free component, items
  with priors keep magnitudes the human order evidence does not constrain.
  `explain` names the true source, and no write-time note fires. Accepted
  under DEC-422 and DEC-424. It goes away once any member gets a human value.
  A follow-up could surface "human order present, unanchored" in elicit if it
  turns out to matter.
- **JSON state meaning.** A queue holding only conflicts or only probes
  moves from `candidates` to `stalled` or `stable`. The `pending_conflicts`
  field is additive. No shipped skill was found reading the state token, but
  that search covered `.agents/skills` only.
- **Golden churn.** Covered by diff review (sec-7).
- **Disclosure after a write costs a pipeline reload.** The cost is one extra
  corpus load per value write. That is acceptable for an interactive verb.
  If the reload fails, the failure is disclosed and the write is not undone.

