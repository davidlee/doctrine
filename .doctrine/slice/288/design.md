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
    rec[value-evidence writes<br/>compare record/withdraw · value set/pin/clear<br/>gauge disclosure: one read, before/after in memory — new]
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
third time. It reads the comparison components before and after the write,
because a write can split a component (sec-3). `channels::rankable` (not
drawn) is the one predicate for "the set `next` ranks", and `next`,
`explain` and elicit share it (sec-4).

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

### Caller contract

The classifier only chooses the rung. Each reader keeps its own gates, as
today:

| reader | claims passed | kinds | no rung found |
|---|---|---|---|
| scoring + burndown (`effective_raw_value`) | `Some` for value-bearing kinds, `None` otherwise | all | `DEFAULT_VALUE` if value-bearing, else `None` |
| rows / `explain` (`value_source_reason`) | `Some` | value-bearing only (inert kinds get no reason, unchanged) | `None` (line omitted) |
| `show` (`resolve_value_reason`) | `Some` for every kind | all; inert claims annotated `scoring-inert` | `None` (line omitted, never the default) |

So the readers do not agree on everything, and they are not meant to:
- an inert kind with a readable projection scores from it but shows no
  score-facing reason
- `show` displays an inert claim that scoring ignores
- a value-bearing item with no evidence scores at the default with no reason
  line

The parity invariant below covers only the rung. These differences stay as
they are, and sec-7 tests each one against an independent expected output.

### Invariants

- An item with a human or pin claim resolves to the claim. Unchanged.
- An item in an anchored component resolves to its projection. Unchanged.
- An item in an anchor-free component resolves to its prior if it has one,
  otherwise to the gauge. **This is the only change in behaviour.**
- Where a reader produces both a score and a reason, both come from the same
  rung (sec-7 tests it against independently stated expectations).

### Consequence to carry

In an anchor-free component, items with priors keep magnitudes the human
order evidence does not constrain. In the ISS-547 scenario, IMP-430 and
IMP-431 were judged equal by a human. They now resolve to their agent priors,
3.0 and 2.0. `explain` names each source as "agent claim". The human
`--equal` still counts in the component's rater split. It shapes no value
until someone sets a human value on a member. DEC-422 accepted this, and
DEC-424 left it silent at write time, because no member is on the gauge.
Elicit's `stable` wording is scoped to match (sec-4). It is listed as a
residual (sec-8).

(On the live corpus, IMP-431 has since received a human value of 1.8, so it
no longer shows this case. Verification uses a fixture, sec-7.)

<!-- doctrine:section sec-3 -->
## Gauge disclosure at write time

### Current behaviour

A write that leaves items valued by the gauge prints nothing about it. The
user finds out later, from a score that moved (ISS-547).

### Target behaviour (DEC-424)

After a write that changes value evidence, the command names every member of
the affected value components whose value now resolves to the gauge. It
prints the names on stderr, after the write's normal stdout line. It prints
nothing when no such member exists, and only when the check read the whole
corpus.

An example on a hypothetical corpus. P, Q and R have no human value and no
agent prior, and an earlier row recorded Q > R:

```text
$ doctrine compare record P Q --equal --frame equal-effort
compare: captured .doctrine/comparisons/2026-12-04-….toml — session 01a2…
note: valued by the gauge (no human value in their comparison component): P, Q, R
  calibrate with: doctrine value set <id> <magnitude> --rater human
```

R is named because the earlier row put it in the same component as Q. An
item in that component with an agent prior would not be named (DEC-422).
Only a human or pin value calibrates a component. An agent value never
anchors projection (REV-024), so the hint names `--rater human`.

"Resolves to the gauge" means `resolve_value_reason` returns `ValueGauge`.
That is the ladder walk `explain` uses (sec-2). Under DEC-422 an item with
an agent prior is never named.

### What a write affects

A write changes value evidence through the rows whose resolution it
changes, and that is not always the row it names:
- Supersession takes effect before domain gating
  (`src/comparison/resolve.rs`), so an estimate row can retire a value
  anchor.
- Tombstoning a superseding row (`compare withdraw`) revives the row it had
  superseded, so a withdrawal can bring a value comparison back.

No rule based on the verb can see all of these. Comparing the pipeline
before and after this write can (see below):

- **Affected rows:** every row whose resolution status differs between the
  before and after pipelines, plus this write's own rows. That covers new,
  superseded, withdrawn, tombstoned and revived rows alike. Both pipelines
  are computed from the same read, so another writer's concurrent session
  can never be counted as this write's effect.
- **Value rows:** affected rows with domain `value`. Priority-domain rows
  resolve `InertDomain` and never count.
- **Touched subjects:** the `a` and `b` of every value row. If there are
  none, the disclosure is skipped and prints nothing.

Every verb that writes comparison rows (`compare record`, `compare withdraw`,
`value set`, `value pin` with or without `--retire`, `value clear`) runs this
one rule. No verb has its own domain logic.

### Why both before and after, and from one read

A write can split a component. With a human value on A, and A > B > C,
recording C > A closes a cycle. The compile step's C3 rule removes every
edge on the cycle. B and C fall onto the gauge, and B is no longer reachable
from either endpoint of the new row. So the scope is the union of each
touched subject's component **before** the write and **after** it.

The verb reads the corpus once, before it writes: the entity scan (for
lifecycle statuses) and the ledger sessions. *Before* is
`pipeline_from_sessions(sessions, …)`. *After* is the same call over those
sessions plus the session this write appends, built in memory. Every verb
already builds that session before writing it. The second pipeline
therefore differs from the first only by this write. A row another process
appends in the meantime is outside both (SPEC-024 allows concurrent
sessions), and the corpus is read once, not twice.

```mermaid
sequenceDiagram
  participant V as verb (shell)
  participant D as disk
  participant G as gauge core (pure)
  V->>D: scan entities (keep diagnostics) + load sessions
  V->>V: build this write's session
  V->>D: append session (the write)
  V->>G: pre = pipeline(sessions), post = pipeline(sessions + own)
  G-->>V: touched_subjects(pre, post) → gauge_members(pre, post, touched)
  V->>V: print note, plus a coverage warning if the scan was degraded
```

The diagram shows the order of work in a disclosing write. The only disk
read comes before the append, and both pipelines are computed in memory
from it.

### Shape

The pure core sits beside `resolve_value_reason` in `src/priority/surface.rs`:

```rust
/// Members of the touched subjects' value components (before ∪ after the
/// write) whose value resolves to the gauge after it. Sorted, deduplicated.
pub(crate) fn gauge_members(
    pre: &comparison::Pipeline,
    post: &comparison::Pipeline,
    touched: &BTreeSet<String>,
) -> Vec<String>;

/// Endpoints of value-domain rows whose resolution differs between `pre`
/// and `post`, or that `post` alone holds. `post` must be `pre`'s sessions
/// plus this write's own session, so the diff is exactly this write. Pure.
pub(crate) fn touched_subjects(
    pre: &comparison::Pipeline,
    post: &comparison::Pipeline,
) -> BTreeSet<String>;
```

It reads components through one new accessor in `src/comparison/project.rs`.
The accessor reuses the private `adjacency` and `components` helpers, which
the gauge spread (P8) already uses:

```rust
/// Every entity in `entity`'s connected component of the value constraint
/// graph: retained strict edges plus class membership, `entity` included.
/// Quarantined and incomparable rows link nothing. Empty when the entity has
/// no row evidence.
pub(crate) fn component_entities(cs: &ConstraintSet, entity: &str) -> BTreeSet<String>;
```

### Degraded reads (STD-003)

Today's root loader, `load_comparison_pipeline_for_root`
(`src/priority/graph.rs`), throws away the entity scan's diagnostics. The
disclosure path does not use it. The shell helper (in
`src/commands/compare.rs`, which `facet.rs` already calls into) is split in
two around the write. `GaugeCheck::read(root)` scans with a diagnostics
vector it keeps and loads the sessions. `GaugeCheck::disclose(&self, own:
&ComparisonSession)` runs after the append.

- If the scan reports unreadable entities, the note leads with
  `gauge check incomplete: N entities unreadable (<ids>)`. The answer that
  follows is not presented as clean, and an empty result says "none found
  among readable entities", never nothing.
- **The disclosure adds no new way for a write to fail.** Whether the
  ledger read is mandatory depends on the write's validation path today,
  not on the verb:

  | path | ledger read today | on read failure |
  |---|---|---|
  | `compare record --supersedes` | validates the target | refuse (unchanged); `GaugeCheck` reuses the sessions |
  | `value set` / `value pin` with `--supersedes` (via `record_anchor`) | validates the target | refuse (unchanged); reuse |
  | `compare withdraw` | resolves the target, checks tombstones | refuse (unchanged); reuse |
  | `value clear`, `value pin --retire` | loads the live anchors | refuse (unchanged); reuse |
  | plain `compare record`, plain `value set`, fresh `value pin` | none | advisory: append, then warn in place of the note |

  On an advisory path, `GaugeCheck::read` is the only ledger read. Its
  failure never blocks the append.
- The entity scan is always advisory for the disclosure. A degraded scan
  gives the "incomplete" note above. A failed scan gives a warning in place
  of the note.
- In both cases the write has already succeeded and the command exits 0.

<!-- doctrine:section sec-4 -->
## Elicit queue

Three fixes to `compare elicit`, all for ISS-546.

### Frontier (inq-4, inq-10)

Today `build_elicit_inputs` (`src/commands/compare.rs`) ranks every scored
entity, terminal ones included, and takes the top `depth`. After this slice
it first keeps only the set `next` ranks: actionable and not promoted.

That predicate is written out four times today: `next`'s rows,
`frontier_projections` (which feeds `next`/`explain` tensions), and
`explain`'s `on_frontier` check, all in `src/priority/surface.rs`, plus elicit
once this slice adds it. It becomes one named function,
`channels::rankable(g, k)`, and all four sites call it.

Membership is shared, order is not. `next` orders its set by surviving
`after` (sequence) predecessors, breaking ties by score. (A `needs`
predecessor that is not terminal blocks its dependent, so the dependent
never enters the set.) Elicit keeps its
current order, which is score descending with id as the tiebreak, and takes
the first `depth`. So elicit's band is not a prefix of `next`'s page. A
sequenced pair can appear in the opposite order, and that is intended: the
band picks the items whose value order matters most, not the delivery
sequence.

**No terminal subject, from any source.** Terminal items stay in the
comparison system as evidence for inference (RFC-019). They are never put to
a person as the subject or the target of a question. The shell passes
`ElicitInputs.terminal: BTreeSet<String>`.

| source | rule |
|---|---|
| comparison (band pairs) | band is `rankable` only |
| anchor review | skip a terminal suspect |
| claim reprobe | skip a terminal item |
| sizing probe, subject | band is `rankable` only |
| sizing probe, target | target pool (`estimated_costs` and the tier map) excludes terminal items, both in-band and in the corpus-median fallback |

An anchor review on a live suspect still lists every row in its quarantined
conflict, including rows that involve a terminal item. Those rows are
evidence about the live suspect's anchor, not a question about the terminal
item. Blocked and promoted subjects keep their conflict entries, because a
conflict on a blocked item still needs resolving before it unblocks.

### State (inq-5, inq-8)

The state answers one question: does an entry exist that would settle part
of the *evidence-bounded value_dim order*? (Defined below.)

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

**Which order.** The verdict system (`query::determined`) compares two items
by `w_A·v_A − w_B·v_B`, where `w = multiplier × the partner's cost`. The `v`
values range over every value that the active comparison evidence and its
anchors still admit. A pair is *determined* when that sign is fixed across
the whole admitted region. So `stable` and guaranteed yield refer to the
**evidence-bounded value_dim order**: the order under current multipliers
and costs, over the values the evidence admits. Three orders need keeping
apart:

| order | what decides it | used by |
|---|---|---|
| raw comparison order | rows and anchors only | nothing on its own |
| evidence-bounded value_dim order | admitted values × current weights | elicit `stable`, yield |
| point value_dim order | each item's resolved point value (sec-2) × weights | the value term of the score |
| `next` delivery order | full score (risk, leverage, optionality and the attenuated value term) with surviving `after` precedence | `next` |

Elicit speaks only to the second row. The point and delivery orders can
both differ from it, and from each other.

Example: two items judged equal by a human, anchored at 4, with equal
multipliers and costs 1 and 2. They tie on raw comparison order, but the
cheaper one is strictly ahead on evidence-bounded order.

Under DEC-422 the evidence-bounded order and the point order can also
differ. Two items judged equal in an anchor-free component, with equal
effective weights (equal multipliers and costs), are a determined tie on the
evidence-bounded order. They keep different agent priors, so their point
values differ. The `stable` footer keeps "value_dim order" and narrows it:
"the value_dim order the comparison evidence admits (current weights) among
the current top-K members is determined; scored values may differ where
agent priors stand in for unanchored values". SPEC-024's new requirement
uses the same definition (sec-5).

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
  `pipeline.estimate_claims.anchored`, minus terminal items.
- `SizingTarget.tier_label: String` becomes `tier: ClaimTier`. The local
  `tier_fn` closure is deleted.
- One `fn claim_tier_label(ClaimTier) -> &'static str` returns the existing
  labels (`pin`, `human claim`, `agent claim`, `migrated claim`). Both the
  probe reason text and the `size:` render line use it.

An empty label can no longer be represented. JSON is unaffected: its
`target` object carries `id` and `estimate` only.

**The demotion setting is unchanged.** With `demote_agent_evidence` on, the
shell adds agent and migrated estimate priors to `estimated_costs`. Targets
are still gated by the anchored-tier map, so priors never become targets.
That holds today, and the map change keeps it. A subject whose cost comes
only from a prior is still marked bare, and its row gate still suppresses its
probe. That diverges from ADR-015 §1, which says the setting keeps such
claims probe-eligible. This slice leaves the divergence alone and records it
as follow-up work (sec-8). Tests pin the target pool under both settings, so
the map change cannot widen it.

<!-- doctrine:section sec-5 -->
## Governance

One revision (DEC-423) carries every change below. It is authored and
approved before the code that depends on it lands.

**The order DEC-422 sets**, stated once here and copied verbatim into each
target:

> pin > human claim > comparison projection (`Authored`/`Projected`) > agent
> claim > migrated claim > gauge > default

The legacy `[value]` facet rung is dropped from every statement of the
order. Its retirement trigger fired under REV-026, and the code no longer
has the rung. The anti-laundering text from REV-024 is kept word for word.

### Value-order targets

Every active statement of the order is in scope:

| target | section | change |
|---|---|---|
| ADR-015 | §1 value-source resolution | new order; rationale from DEC-422 (the gauge is an anchor-free placeholder, not evidence of magnitude; the cost ladder already ranks it this way) |
| ADR-015 | §4 fixed policy list ("value-source resolution order …") | new order |
| ADR-015 | §5 explain contract | `explain` names the gauge source, its judgement count and the calibration hint; the gauge appears only when no prior exists |
| SPEC-024 | Responsibilities (the `effective_raw_value` seam line) | new order |
| SPEC-024 | "The value derivation and the seam into the priority graph" | new order; the gauge moves out of the projection sentence |
| REQ-344 | description (its pin … default list) and the acceptance criterion naming the ladder | new order in both; claim-tier order and the Pin/Human anchor gate are untouched |
| PRD-011 | documentary pointer to the ladder | new order |

The sweep that found these (a text search of `.doctrine`, `install`,
`memory` and `.agents` for the old ordering phrases, with ADR-015 as the
positive control) also found the order in RFC-020, REV-024, and the SL-220 and SL-222
slices. Those are historical records. They are not edited, and the new REV
supersedes them on this point.

### Elicit requirement (new, SPEC-024)

- The elicit band is drawn from the set `next` ranks (actionable, not
  promoted), ordered by score.
- No elicitation source offers a terminal item as a subject or a target.
  Terminal evidence stays available for inference.
- The queue reports `candidates` only when a comparison or anchor-review
  entry has positive guaranteed yield. Otherwise it reports `stalled` or
  `stable` by pool determinacy.
- `stable` and yield refer to the evidence-bounded value_dim order: the
  value_dim order under current multipliers and costs, over the values the
  active comparison evidence admits. They do not refer to scored point
  values.
- Pending human conflicts and sizing debt are disclosed beside the state.

### What it supersedes

SL-217 rule D15 had two parts. Its precedence rule ("any entries ⇒
`candidates`") is superseded by the yield rule above. Its stability scope
("internal order among current top-K members, not membership") is kept and
narrowed to the evidence-bounded value_dim order, with scored values named as a separate order. SL-217 is closed. Its
design stays as historical provenance and is not edited.

<!-- doctrine:section sec-6 -->
## Code impact

| path | change |
|---|---|
| `src/priority/graph.rs` | add `ValueRung` + `value_rung`; `effective_raw_value` reads it (sec-2) |
| `src/priority/surface.rs` | `resolve_value_reason` reads `value_rung`; add `touched_subjects(pre, post)` and `gauge_members(pre, post, touched)`; `next` rows, `frontier_projections` and `explain`'s `on_frontier` call `channels::rankable` |
| `src/priority/channels.rs` | add `rankable` = `actionable && !promoted` |
| `src/comparison/project.rs` | add `component_entities` over the existing component helpers |
| `src/priority/elicit.rs` | state rule; `pending_conflicts`; terminal exclusion in the anchor-review and claim-reprobe sources; `SizingInputs` tier map; `SizingTarget.tier`; `claim_tier_label` |
| `src/commands/compare.rs` | elicit: `rankable` band filter, `terminal` set, terminal-free target pool and tier map, render of the conflict count, tier label and reworded `stable` footer, JSON `pending_conflicts`. Writes: `GaugeCheck` (one read before the append with retained scan diagnostics; after-pipeline built in memory from the read plus the write's own session), called from `run_capture` and `run_withdraw` |
| `src/commands/facet.rs` | `run_value_set`, `run_value_pin`, `run_value_clear` open a `GaugeCheck` (reusing the sessions their validation loads on a supersede, retire or clear path, else reading advisorily), append, then call `GaugeCheck::disclose` |
| `src/priority/findings.rs` | frontier filter calls `channels::rankable` (added at reconcile, RV-438 F-4) |
| `src/comparison/store.rs` | `load_pipeline` deleted — no caller after `graph::pipeline_from_scan`; its tests call `load_sessions` + `pipeline_from_sessions` (added at reconcile, RV-438 F-4) |
| `src/comparison/wire.rs` | `Clone` on `SessionHeader`, `Tombstone`, `ComparisonSession`, so `disclose` builds `sessions + own` in memory (added at reconcile, RV-438 F-4) |

Not changed: `src/comparison/claims.rs`, `src/comparison/resolve.rs`, the
projection's placement maths, `src/priority/render.rs` (the `ValueGauge` text
already names the gauge), `load_comparison_pipeline_for_root` (its discarded
diagnostics are pre-existing debt, recorded in sec-8; the new path does not
use it), and priority weights.

Governance artefacts: one new REV covering ADR-015 §1/§4/§5, SPEC-024, REQ-344
and PRD-011 (sec-5).

<!-- doctrine:section sec-7 -->
## Verification

Unit tests sit beside the code they cover. Each test states its expected
output independently. None passes by comparing two outputs of the code under
test.

**Value ladder (sec-2)**
- `iss547_equal_pair_with_priors_resolves_to_priors`: a fixture first checks
  its precondition (no human or pin value in the component), then asserts
  values 2.0 and 3.0 and "agent claim" reasons. The same fixture asserts 1.0
  and gauge reasons on today's ladder, so the test fails before the change.
- `gauge_member_without_prior_resolves_to_gauge`
- `projected_member_outranks_prior`: an anchored component is unchanged.
- Caller contract, one test per row of the sec-2 table, each with stated
  expected values: a scored item at the default with no reason, an inert-kind
  projection that scores without a reason, an inert claim shown by `show` and
  ignored by scoring, and a `show` line omitted when there is no evidence.
- `burndown_delivered_value_uses_prior_over_gauge`: an expected delivered
  value for a fulfilled target whose value moves from gauge to prior.

**Write-time disclosure (sec-3)**
- `component_entities_spans_classes_and_edges`. Negative controls: a
  quarantined edge links nothing, and an incomparable pair stays as two
  singletons.
- `cycle_split_names_unreachable_member`: with a human value on A and
  A > B > C, recording C > A names B and C. B is not reachable from either
  endpoint after the write.
- `estimate_row_superseding_value_anchor_discloses`: the retired value row's
  subject counts as touched.
- `withdrawing_superseder_revives_value_row_and_discloses`: with a human
  value on A, A > B and B > C, and C > A held superseded by an estimate row,
  withdrawing that estimate row revives C > A, and the note names B and C.
- `concurrent_disjoint_append_not_attributed`: a sessions directory gains an
  unrelated anchor-free equal-effort row on P/Q between the read and the
  append. An estimate write on X/Y stays silent, because the after-pipeline
  is built from the read plus its own session.
- `priority_domain_write_is_silent`, and
  `estimate_write_without_value_supersession_is_silent`.
- `gauge_members_skips_prior_bearing_members`, and
  `gauge_members_silent_for_anchored_component`.
- Probe (STD-003): a corpus holding one entity that exists but cannot be
  parsed, and that supersedes a member. A valid `compare record` succeeds.
  stderr names the unreadable entity and says "incomplete", and the result is
  never printed as a clean empty one.
- Shell: `value_clear_last_anchor_discloses_gauge_members`, and the hint line
  carries `--rater human`.
- Failure branches: `withdraw_with_unreadable_session_still_refuses` (the
  mandatory read keeps its refusal), and
  `plain_record_with_unreadable_session_appends_and_warns` and
  `plain_value_set_with_unreadable_session_appends_and_warns` (advisory: the
  write lands, a warning replaces the note), and
  `value_set_supersedes_with_unreadable_session_still_refuses`.

**Elicit (sec-4)**
- `terminal_item_never_enters_band`, and `promoted_item_never_enters_band`.
- `band_is_score_ordered_not_sequence_ordered`: a pair linked by a surviving
  `after` edge, plus a blocked item with the highest score that stays out of
  the band.
- `terminal_subject_raises_no_anchor_review_or_reprobe`
- `terminal_target_never_offered`: with only a closed, human-estimated item
  as a target, no probe is offered against it. A live target outside the band
  is chosen instead when one exists.
- `probe_only_queue_indeterminate_reports_stalled`, and
  `probe_only_queue_determined_reports_stable`, tested separately.
- The existing off-band anchor-review witness
  (`anchor_review_not_k_gated_…`) keeps asserting its two retained suspects
  (R or S), and now asserts `stable` and `pending_conflicts == 2`. So
  deleting the entries cannot pass the state test.
- `stable_is_weighted_not_raw`: a human-equal class anchored at 4, with
  equal multipliers and costs 1 and 2. The pair is determined, with the
  cheaper item strictly ahead, so it is not a raw-order tie.
- `stable_footer_scopes_to_admitted_values`: the ISS-547 shape (an equal pair
  with equal multipliers and costs, and unequal priors) gives `stable`, and the footer names the
  evidence-bounded order and the scored-value caveat.
- `sizing_target_tier_comes_from_estimate_claims`: a target with a human
  estimate claim and no value claim renders `human claim`.
- `sizing_target_pool_unchanged_under_demote_knob`: through
  `build_elicit_inputs` with the setting on and off.
- Render: there is no `, )` and no `( backing)` in any human render fixture,
  and `pending_conflicts` is present in JSON.

**Goldens.** A golden that moves is reviewed diff by diff. Each moved row
is attributed to one or both of two causes. A row that neither explains is
a defect.

1. *The ladder change (sec-2).* Classified further as:
   - *direct*: its own value source moved from gauge to prior.
   - *derived*: its score moved through a term that reads another item's
     value, where that item is a direct mover. That includes leverage and
     one-hop optionality (both read the base value) and burndown (which
     reads the raw rung value).
   - *positional*: only its rank or page membership moved, because a direct
     or derived mover's score moved.

   The review names the direct mover each such row traces to.
2. *An intended elicit change (sec-4),* checked against its own rule and
   needing no score delta:
   - an entry removed because its subject or target is terminal or promoted
   - a state token changed by the yield rule
   - a `pending_conflicts` count
   - a reworded `stable` footer
   - a filled tier label

   This includes the refills and retargeting those rules cause: a live
   item entering the band, or a sizing target changing, once a terminal
   entry leaves. For example, the live sizing probes on closed RSK-003 and
   RSK-008 disappear with no value-domain change.
3. *Both, jointly.* Some rows need both causes. For example, a terminal
   item leaves the band, and the refill is a live item whose score rose
   from gauge to prior. The review names the direct mover and the sec-4
   rule together.

**Live corpus (VA, by agent).** `compare elicit` offers no terminal subject
or target, and does not say `candidates` over a queue that holds only probes
or conflicts.

<!-- doctrine:section sec-8 -->
## Risks and residuals

- **Human order that shapes no value.** In an anchor-free component, items
  with priors keep magnitudes the human order evidence does not constrain.
  `explain` names the true source, and the elicit `stable` wording is scoped
  to the evidence-bounded value_dim order (sec-4). No write-time note fires. Accepted under
  DEC-422 and DEC-424. It goes away once any member gets a human value.
- **JSON state meaning.** A queue holding only conflicts or only probes
  moves from `candidates` to `stalled` or `stable`. The `pending_conflicts`
  field is additive. No shipped skill was found reading the state token, but
  that search covered `.agents/skills` only.
- **Golden churn.** Each moved golden row is attributed to the ladder change or to an intended elicit change (sec-7).
- **Disclosure cost.** A comparison write now reads the corpus once and
  builds two pipelines in memory. That is acceptable for an interactive
  verb.
- **Pre-existing, left out of scope (follow-up work):**
  - `load_comparison_pipeline_for_root` throws away scan diagnostics, which
    STD-003 forbids. `compare list` uses it, and this slice's new path
    avoids it. It belongs to ISS-492, which covers every scan caller that
    drops diagnostics.
  - With the `demote_agent_evidence` setting on, a subject whose cost comes
    only from a prior is still not offered a sizing probe, which diverges
    from ADR-015 §1 (sec-4). Tracked as ISS-549.

