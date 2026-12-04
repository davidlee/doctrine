# Notes SL-288: Elicit frontier and gauge fallback

Durable per-slice scratchpad — tracked in git. The place to lift anything from a
disposable phase sheet (`.doctrine/state/.../phase-NN.md`) that must survive
`rm -rf` before the slice close-out audit harvests it.

## Harvest
<!-- single-copy: updated in place each harvest; ids only, never restated content -->
fresh-as-of: 2026-12-04 · audit (RV-438 concluded) · 537f9d018

### Produced
- PHASE-01 — REV-077 authored + approved, not applied (1483f4959, 4187cee74).
- PHASE-02..07 — addb4a2c8, 4fddad663, fe24dbc3b, 2f9a5dba2, 2cadd619c, 08d69abeb; gate green, 14/14 VTs pass; no golden moved.
- RV-437 — Codex code review over PHASE-05..07, concluded (6312e4757, 521146c7f, dd40ef0ba).
- minted: ISS-550 — projection debug_assert can fire post-append (frozen file); ISS-551 — load_sessions drops dir-entry errors; CHR-185 — shared priority test fixture module.
- RV-438 — reconciliation audit, concluded: 6 findings verified, no code defect; Reconciliation Brief = reconcile's worklist.
- Reconcile obligations: RV-438 brief (supersedes the pointer below); see § Autonomy log (ADR-015 §1 absent-value bullet; SPEC-024 `load_pipeline` drift; FR-005 narrowing per DEC-425; RV-437 F-5).

### Learned
- mem.fact.comparison.terminal-rows-stay-active — terminal items' rows still bound live values.
- mem.fact.revision.introduce-vs-create — REV `introduce` = new requirement, `create` = new spec.
- `verify-vt` reports a single-commit phase UNATTRIBUTABLE until `slice record-delta --commit` (observation recorded, 642e97730).

### Open
- DEC-425 — elicit conflict questions follow evidence, not status (user ruling; narrows REV-077 FR-005 at /reconcile).
- QUE-230 — can an anchor review carry positive yield (dead-arm suspicion, PHASE-04).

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
- **PHASE-04 gate:** `./target/debug/doctrine check gate` exit 0 on the
  PHASE-04 tree (pre-commit, 2026-12-04): clippy clean, 131 test targets ok,
  bun bridge 22 pass. EX-8.
- **PHASE-04 VA-2 (live corpus, fresh `./target/debug/doctrine`):**
  `compare elicit` → one entry, `[sizing-probe]` `size: RSK-006 — which is
  more work vs ISS-515 (est 0.74, human claim)?`, reason `… against ISS-515
  (human claim backing)`; `state: stalled at depth 8: greedy one-step yield
  exhausted — NOT a stability claim (a bridge question may remain); 5 top-K
  item(s) carry unresolved sizing — costs may move on new evidence`.
  `--json` → `state: "stalled"`, `pending_conflicts: 0`, one entry
  (`sizing-probe`), target `{"estimate":0.7375,"id":"ISS-515"}`. RSK-006 and
  ISS-515 are both `open`. No terminal subject or target; a probe-only queue
  no longer reports `candidates`. EX-7.
- **PHASE-04 VA-3:** new/updated tests state literal states, counts (e.g.
  `· 3 conflicts pending`, JSON `3`; zero case `0`), ids and the full footer
  string. EX-9.
- PHASE-04 passes: Sonnet capsule-worker T1 red tests (13 red on assertions,
  2 pinning tests green; could not reach a positive-yield anchor review
  through `assemble`). pi `implement` T2 green (54 req, ~$0.05), clean first
  pass incl. the extracted `queue_state` and its witness test.

- **PHASE-05 gate:** `./target/debug/doctrine check gate` exit 0 on the
  PHASE-05 tree (pre-commit, 2026-12-04): clippy clean, all test targets
  green, bun bridge 22 pass. EX-4.
- **PHASE-05 VA-1:** `gauge_members` (surface.rs) classifies each member by
  calling `resolve_value_reason(post, m)` and matching `ValueGauge`; it walks
  no rung itself. `resolve_value_reason` maps `graph::value_rung`, the one
  ladder `effective_raw_value` also reads. `component_entities` reuses
  project.rs's `adjacency` + `components`. EX-3.
- **PHASE-05 VA-2:** the eight tests state literal sets/vecs; fixture
  preconditions (row `ResolutionStatus`, gauge-or-not) are asserted first.
  Wrong-implementation check by reasoning: comparing compilation status too
  makes cycle-split touched {A,B,C}; post-only components make it ["C"] —
  both fail the stated literals. EX-5.
- PHASE-05 passes: Sonnet capsule-worker T1 eight red tests + stubs (fixtures
  validated by a temporary implementation, restored). pi `implement` T2 green
  (20 req, ~$0.02), clean first pass; orchestrator replaced its O(n²) uid
  lookup with a map.

- **PHASE-06 gate:** `./target/debug/doctrine check gate` exit 0 on the
  PHASE-06 tree (pre-commit, 2026-12-04): clippy clean, all test targets
  green (doctrine bin 5243 pass), bun bridge 22 pass. EX-10.
- **PHASE-06 VA-3:** `run_capture` reads `GaugeCheck::read` once; only the
  `--supersedes` path takes `check.sessions()?` (refusal kept); plain record
  never reads the ledger itself. `run_withdraw` takes `check.sessions()?` in
  place of its own `load_sessions`. Both print `check.disclose(&session)` —
  the session they appended — on stderr after the stdout line. `GaugeCheck`
  and `load_comparison_pipeline` both build through
  `graph::pipeline_from_scan` (one status map, one projection config); no
  call to `load_comparison_pipeline_for_root` on the path. Tests assert full
  literal stderr / line vectors; the F-4 probe (SL-001, SL-002, SL-003 under
  `gauge check incomplete: 1 entities unreadable (SL-004)`) and its readable
  control (SL-001, SL-003) state different sets; the concurrent test carries
  an attributed-append control. EX-3, EX-4, EX-7, EX-11.
- **PHASE-06 golden attribution:** no golden or test-data file moved; the
  only behaviour change is new stderr lines on `compare record|withdraw`.
- PHASE-06 passes: pi `implement` T1 `pipeline_from_scan` seam (23 req,
  ~$0.015). Sonnet capsule-worker T2 red tests (5 unit, 4 e2e) + GaugeCheck
  skeleton, fixtures validated with a temporary impl. pi `implement` T3
  green + wiring (32 req, ~$0.03), clean first pass.

- **PHASE-07 gate:** `./target/debug/doctrine check gate` exit 0 on the
  PHASE-07 tree (pre-commit, 2026-12-04): clippy clean, 131 test targets ok,
  bun bridge 22 pass. EX-6.
- **PHASE-07 VA-1 (freeze, EX-4):** `git diff 58704ccb0..HEAD` over
  claims.rs, resolve.rs, render.rs: empty. project.rs: two additive hunks
  (`component_entities` + its test, a `use` line) — no placement-maths line
  touched. graph.rs: ladder hunks (`ValueRung`/`value_rung`, PHASE-02,
  in scope), doc-comment hunks, and `load_comparison_pipeline` split into
  `load_sessions` + `pipeline_from_scan` (PHASE-06); the body of
  `load_comparison_pipeline_for_root` is unchanged (its only hunk is a doc
  comment on the next fn). No weight value changed ("weights" hits are
  footer text). PHASE-07 itself touches only compare.rs/facet.rs.
- **PHASE-07 VA-2 (live corpus, fresh binary):** `doctrine explain IMP-431`
  → `value 1.8 — human claim (2026-12-03)`; score line `value 1.6` (base).
  No undisclosed 1.0. EX-5.
- **PHASE-07 VA-3:** each value verb reads `GaugeCheck::read` once after
  entity resolve; `--supersedes` validation reads `check.sessions()` through
  `record_anchor`'s lazy source; `value clear` / `pin --retire` take
  `active_value_anchors(check.sessions()?, …)`; each prints
  `print_disclosure(&check, &session)` on stderr after its stdout line, over
  the session it appended; no second `load_sessions` on a value path. Estimate
  diff: only `|| load_sessions(&root).map(Cow::Owned)` and `(path, _session)`
  destructuring — read points, refusals, output unchanged; estimate tests
  unedited and green. New tests state literal note vectors / line prefixes
  / file counts. EX-1, EX-3, EX-7, EX-9.
- PHASE-07 passes: Sonnet capsule-worker T1 tests (8 unit green-on-arrival
  as contract pins, 2 e2e red on empty stderr; fixtures validated with a
  temporary hack, restored). pi `implement` T2 green (27 req, ~$0.024),
  clean first pass.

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

## Golden attribution — PHASE-04

No golden file moved (`e2e_priority_golden` and every other golden target
pass unedited). Pinned expectations that moved, each to one sec-4 rule:

- `sizing_probe_surfaces_for_unsized_subject_and_gates_candidates` →
  `…_without_setting_candidates`: Candidates → Stalled{2} · state token by
  the yield rule.
- `anchor_review_not_k_gated_and_keeps_determined_pool_as_candidates` →
  `…_reports_stable_with_pending_conflicts`: Candidates → Stable{2},
  `pending_conflicts == 2` · yield rule + conflict count.
- `state_footer_names_depth_disclaims_and_scopes_m0`,
  `render_stable_is_member_scoped`,
  `demote_agent_evidence_reenters_pair_with_disclosure`: stable text ·
  reworded footer.
- Probe reason / `size:` line now carry the tier (`human claim`) where they
  were empty · filled tier label.
- Live corpus: the queue moved from `candidates` to `stalled` · yield rule.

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
- PHASE-04 · footer renders `top-{depth}` for the design's "top-K" (as the
  old footer did); otherwise verbatim, prefixed `stable: ` · reading of
  "verbatim" · decided.
- PHASE-04 · the state rule is a pure `queue_state` fn, and
  `positive_anchor_review_alone_sets_candidates` witnesses it over
  hand-built entries: Sonnet's search found no `assemble` input giving an
  anchor review positive yield (min over revise/uphold looks structurally
  ≤ 0). If that holds, the AnchorReview arm of the rule is dead in practice
  · flag for audit (design sec-4 claim) · decided.
- PHASE-04 · human state-line suffix is asserted e2e only:
  `render_elicit_human` writes straight to stdout · test placement · decided.
- PHASE-03 · seat ruling on charter B's EX-3/C-16 collision: promoted backlog items are `resolved` (terminal), so design sec-4 "promoted subjects keep their conflict entries" contradicts REV-077 FR-005 "no terminal subject". Charter B kept conflict entries for promoted subjects (ElicitInputs.terminal = terminal − promoted). Left as landed; user decides at the morning report (keep as design says, or exclude promoted-terminal subjects too and amend FR-005/design at /reconcile) · escalated.
- PHASE-04 · charter B flags that a positive-yield anchor review appears unreachable through `assemble`; if so the anchor-review arm of the sec-4 state rule never fires · for /audit · deferred.
- PHASE-05 · `component_entities`, `touched_subjects`, `gauge_members` carry `cfg_attr(not(test), expect(dead_code))` until PHASE-06 wires a caller (repo's staged-ahead pattern; remove in PHASE-06) · lint accommodation · decided.
- PHASE-05 · no golden moved: PHASE-05 adds pure functions with no caller outside tests · decided.
- PHASE-06 · deleted `comparison::load_pipeline` (store.rs): after the `pipeline_from_scan` seam it had no non-test caller; its two store tests now call `load_sessions` + `pipeline_from_sessions`. store.rs is outside sec-6's file list; dead-code-with-expect was the alternative · write less code · decided.
- PHASE-06 · derived `Clone` on `SessionHeader`, `Tombstone`, `ComparisonSession` (wire.rs, outside sec-6's list) so `disclose(&self, own: &ComparisonSession)` builds `sessions + own` in memory as the design sketch says, instead of a TOML round-trip · keeps the sketched signature · decided.
- PHASE-06 · `GaugeCheck::disclose` returns nothing when the write touched no value row, even on a degraded scan (design: "If there are none, the disclosure is skipped and prints nothing"); a scan/ledger/pipeline failure gives one `warning: gauge check skipped: …` line · reading of sec-3 · decided.
- PHASE-06 · `GaugeCheck::read` runs before `resolve_participant`, so a refused record also pays one corpus read; no new failure mode · decided.
- PHASE-06 · seat: charter C deleted `comparison::load_pipeline` (no non-test caller after `pipeline_from_scan`); SPEC-024 prose still names it (spec-024.md lines ~103, ~170, ~198) · spec drift for /reconcile (REV or direct edit) · deferred.
- PHASE-07 · `record_anchor` takes a lazy session source (`FnOnce() -> Result<Cow<[ComparisonSession]>>`) rather than `Option<&[…]>`: keeps the read after `validate_judgement`, so estimate refusal order is unchanged (EX-9) and value paths borrow the check's sessions · API shape · decided.
- PHASE-07 · VT-1 unit tests are green against pre-wiring code (they pin disclose-over-the-appended-session and the refusals); the red tests are VT-2's e2e stderr checks, which observe the wiring · test placement · decided.
- PHASE-07 · value verbs read `GaugeCheck` after entity resolve (compare.rs reads it before resolve) — saves a corpus read on a bad id · decided.
- PHASE-07 · facet.rs test module copies four helpers from compare.rs tests (`appended_since`, `gauge_note`, `plant_corrupt_session`, `session_files`); a shared `#[cfg(test)]` comparison fixture module would dedupe them (with PHASE-02's priority fixtures) · out of phase scope · deferred.
- review · RV-437 (Codex code review, PHASE-05..07): F-4 (refusal chain flattened) and F-6 (facet-field errors counted as unreadable entities) fixed in-charter; F-1 → ISS-550 (P3 debug_assert reachable post-append in debug builds; project.rs frozen), F-2 → ISS-551 (load_sessions drops ReadDir entry errors) · deferred.
- review · RV-437 F-3: Codex contested the tolerated disposition with design.md 316-319 (a degraded scan is never answered with nothing); accepted and fixed — a no-touch write on a degraded scan now prints the incomplete lead + none-found; a clean no-touch write stays silent. Supersedes the PHASE-06 log line "disclose returns nothing when the write touched no value row, even on a degraded scan" · decided.
- review · RV-437 F-5: writer-emission and read-before-append are proven by code reading (EX-3/VA-3) and two e2e tests, not by a test interposing between the writer's read and append — test-strength gap for /audit · tolerated, deferred.
- PHASE-03 · **user ruling 2026-12-04, final reply "a) seems more correct"** (an earlier "b)" was withdrawn after the seat showed terminal evidence stays active in the constraint layer and burndown): promoted (terminal) subjects KEEP their conflict entries, as landed in 4fddad663 (ElicitInputs.terminal = terminal − promoted). The (b) code change was made uncommitted and discarded. At /reconcile: narrow REV-077 FR-005 "no terminal subject" so conflict questions (anchor review, claim reprobe) on a terminal item whose evidence still bounds live items stay offered; terminal items remain never comparison/sizing subjects or targets · decided by user.
