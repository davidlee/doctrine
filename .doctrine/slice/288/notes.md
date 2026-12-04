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

## Autonomy log

- PHASE-01 · REV row for the new SPEC-024 requirement is `introduce FR-005`,
  not `create` (CLI: `create` mints a spec, `introduce` a requirement) · plan
  wording slip · decided.
- PHASE-01 · ADR-015 §1 "absent value" bullet ("resolves through projection
  first … unanchored fallback reproduces this same default") is slightly stale
  under the new order; outside sec-5, so not in REV-077. User approved REV-077
  as-is · for `/reconcile` · deferred.
