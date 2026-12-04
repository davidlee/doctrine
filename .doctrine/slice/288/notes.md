# Notes SL-288: Elicit frontier and gauge fallback

Durable per-slice scratchpad — tracked in git. The place to lift anything from a
disposable phase sheet (`.doctrine/state/.../phase-NN.md`) that must survive
`rm -rf` before the slice close-out audit harvests it.

## Harvest
<!-- single-copy: updated in place each harvest; ids only, never restated content -->
fresh-as-of: 2026-12-04 · plan locked → ready · e82aad5e0

### Produced
- Design locked (run dr-01a23bb8, 8 sections; `design.md`) — commits c34abbe9c..c674be9d8.
- Plan: 7 phases (`plan.toml`, `plan.md`), commitment ledger (`commitment-ledger.toml`, 43 rows, C-33 retired → C-37) — 58704ccb0..e82aad5e0. Phase sheets materialised.
- `orchestration.md` — execution sketch (super-orchestrator; PHASE-01 attended).
- RV-434 F-4 response amended to the single-read design, transcribed onto PHASE-06/EX-7, verified; RV-434 done.
- RV-435 (plan, commitments) done: 17 verified (F-14 tolerated — corpus boundary). RV-436 (plan, sequencing) done: 9 verified.
- minted: ISS-549 (design). ISS-492 annotated with the root loader site.

### Learned
- mem.fact.comparison.supersession-domain-agnostic — row effects are not bounded by the writing verb's domain.
- `value_rung` shared classifier removes the ladder-twin drift class (design sec-2).
- The REV CLI refuses a second modify row per target (src/revision.rs OQ-1): one row per entity, per-section excerpts in prose.
- Capture refuses cross-domain anchor supersession, but session parse does not re-check it; the plan states that corpus boundary.

### Open
- PHASE-01 needs the user's approval of the REV (DEC-423) before any code phase.
- REV application is /reconcile's.

## Review passes

- RV-434 (Codex, strong tier, effort high): 6 rounds, 10 findings; 9 verified,
  F-4 answered on the probe route (verified after `slice phases`).
- A further pass is not needed before planning. If one is run, it would probe
  the two mechanisms the pass reshaped most: the sec-3 row-status diff
  (`touched_subjects` over an in-memory post pipeline) against supersession
  chains longer than one hop, and the sec-4 evidence-bounded order wording
  against `query::determined`'s unbounded-side limits. Both are better
  settled by the sec-7 tests at execution than by more prose review.
- Plan review (2026-12-04): RV-435 commitments (Codex strong tier, effort
  high, 4 rounds, 17 findings, 1 blocker) and RV-436 sequencing (Opus
  subagent, 3 rounds, 9 findings). Main repairs: one REV modify row per
  entity; disclosure split into PHASE-06/07; graph.rs pipeline_from_scan seam;
  disclose returns lines; terminal evidence kept; estimate verbs pinned
  unchanged; phase-wide test-oracle exits.
- PHASE-02 passes: Sonnet capsule-worker wrote 13 red-first tests (T1;
  ISS-547 and burndown-prior red on the old ladder with `left: Some(1.0),
  right: Some(3.0)` and `got 0.666…`, the rest green). pi `implement`
  (deepseek-flash, 32 requests, ~$0.04) wrote `ValueRung`/`value_rung` and
  rewired both readers in one pass; misses: a double projection lookup in
  `value_rung` and a speculative doc paragraph justifying the `PartialEq`
  derive — both tidied by the sub-orchestrator.

## Implementation run

Seat: `/super-orchestrator`, main worktree, serial, halt before `/audit`.
Charters: A (PHASE-02), B (03–04), C (05–06), D (07 + Codex code review over
05–07), per `orchestration.md`.

- **PHASE-01 done.** REV-077 authored (1483f4959) and approved by the user in
  session, reply "approved" (4187cee74). Not applied — `/reconcile` applies it.
  Linked `SL-288 related REV-077`.
- **Host gate:** `./target/debug/doctrine check gate` (= `just gate`). Green on
  the starting tree at 4187cee74. Authoritative; run it from the seat's shell.
- **quotient forms:** `read` has cargo/rustc/rustfmt/clippy/just/git(guarded)/
  bun/rg/jq/python3; root read-only, no network. `implement` (write): root
  and `target/` writable; fmt-check, clippy, build, `just validate`,
  `lint-js`, `cargo test -p doctrine -p cordage` and the bun bridge test all
  pass in-form (2026-12-04). No known sandbox-only failures. No form change
  needed. Per-run wall-clock maximum is 900 s.
- **Env warnings:** `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS` unset — spawns run
  in the background and wake the parent by notification. Spawn depth unset
  (fine).
- **Other writers:** `doctrine-durable-core-rfc.md` (repo root, untracked) is
  not ours — never stage it.
- **Focused tests:** `cargo test --bin doctrine <filter>`; e2e
  `cargo test --test <file>`.

- **PHASE-02 gate:** `./target/debug/doctrine check gate` exit 0 on the
  PHASE-02 tree (pre-commit, 2026-12-04): clippy clean, all test targets
  green, bun bridge 22 pass. EX-6.

- **PHASE-03 gate:** `./target/debug/doctrine check gate` exit 0 on the
  PHASE-03 tree (pre-commit, 2026-12-04): clippy clean, all test targets
  green, bun bridge 22 pass. EX-6.
- **PHASE-03 VA-1:** `grep -rn "actionable(" src | grep "promoted("` prints
  only `src/priority/channels.rs:90` — `rankable`'s own body (positive
  control). `rankable(` callers: surface.rs 412/575/639 (+ test 2014),
  findings.rs 488, compare.rs 745 (elicit band). EX-1.
- **PHASE-03 VA-3:** the eight new tests state literal ids, sets and counts;
  `terminal_evidence_still_determines_live_pair` was checked against a wrong
  implementation (terminal rows dropped from `active`) and fails there. EX-8.
- PHASE-03 passes: pi `implement` T1 rankable refactor (16 req, ~$0.01; it
  spun up and removed a scratch `git worktree` under /tmp to isolate clippy —
  unasked, harmless). Sonnet capsule-worker T2 seven red tests (all red on
  assertions; fixtures validated by a temporary hack, restored). pi
  `implement` T3 green (22 req, ~$0.02), clean first pass.

## Golden attribution — PHASE-02

No golden row moved. `tests/e2e_priority_golden.rs`, every other `e2e_*golden`
target and the in-file goldens (incl. `gauge_fed_burndown_golden`) pass
unedited; `git status` shows no test-data change. Reason: no golden fixture
puts a value prior (agent or migrated value claim) on a gauge-projected
member — the fixtures' "agent" rows are order rows, not value claims — so
the one behaviour change (C-07: prior over gauge in an anchor-free component)
has no direct mover in them, hence no derived or positional rows. EX-5 holds
with zero rows to attribute.

## Golden attribution — PHASE-03

No golden row moved: every `e2e_*golden` target, `tests/e2e_compare_elicit.rs`
and the in-file goldens pass unedited; no test-data file changed (evidence). Inference: no golden
fixture holds a terminal, promoted or blocked item inside the elicit band or
target pool, so no sec-4 rule had a row to move. EX-5 holds with zero rows.

## Autonomy log

- PHASE-01 · REV row for the new SPEC-024 requirement is `introduce FR-005`,
  not `create` (CLI: `create` mints a spec, `introduce` a requirement) · plan
  wording slip · decided.
- PHASE-01 · ADR-015 §1 "absent value" bullet ("resolves through projection
  first … unanchored fallback reproduces this same default") is slightly stale
  under the new order; outside sec-5, so not in REV-077. User approved REV-077
  as-is · for `/reconcile` · deferred.
- PHASE-02 · `effective_raw_value_provenance_chain_authored_over_projected_over_gauge_over_default`
  left unedited: it holds no prior, so it never pinned gauge-over-prior and
  passes under the new order; no other test pinned the old order (EX-2) ·
  sketch expected an update · decided.
- PHASE-02 · the ISS-547 "agent claim" reason check lives in a sibling test
  `surface::iss547_equal_pair_reasons_are_agent_claims` (red-first too), not
  inside the graph.rs test: graph tests reaching up into `surface` would
  invert ADR-001 layering · test placement · decided.
- PHASE-02 · ISS-547 / anchored-chain fixtures duplicated in graph.rs and
  surface.rs test modules (graph's `mod tests` is private); a shared
  `#[cfg(test)]` priority fixture module would dedupe ~5 row builders · out of
  phase file set · deferred (candidate backlog chore).
- PHASE-02 · `ValueRung` derives `PartialEq` so the unread `Projected.provenance`
  field (design sketch keeps it) does not trip denied `dead_code` · lint
  accommodation · decided.
- PHASE-03 · Sonnet wrote all seven PHASE-03 tests (VT-1 five, VT-2 two), not
  only the two the sketch names · one contract-test author separate from the
  code author; fixtures needed close reading · decided.
- PHASE-03 · `ElicitInputs.terminal` = terminal class minus promoted; the
  shell's sizing-target pool filter excludes all terminal (promoted
  included). A real promoted backlog item has status `resolved` (terminal
  class), so EX-3 "no terminal subject" and C-16 "promoted subjects keep
  their conflict entries" collide on it; the narrower C-16 wins for conflict
  entries · design clarification, flag for audit · decided.
- PHASE-03 · `terminal_evidence_still_determines_live_pair` control uses rows
  A>T, B>T (pair open, offered) instead of "no T rows": an unconstrained pair
  goes to median-probe, never a comparison · test fixture · decided.
