# Orchestration sketch — SL-288

A working sketch for whoever drives SL-288 from a locked plan to `/audit`. It
is evidence, not a contract: the seat and its sub-orchestrators evolve it, and
log departures in `notes.md` § Autonomy log.

Read first: `plan.toml` (criteria), `commitment-ledger.toml` (each phase's
design quotes — copy the governing rows into the phase sheet), `plan.md`
(sequencing, variances, corpus boundary), `design.md` sec-2..sec-7.

## Shape

```text
seat (/super-orchestrator, human attached for PHASE-01 only)
 │
 ├─ PHASE-01  REV — seat drives it; needs the user's approval
 │
 ├─ charter A  PHASE-02            ladder (heavy: golden attribution)
 ├─ charter B  PHASE-03 + PHASE-04 elicit
 ├─ charter C  PHASE-05 + PHASE-06 disclosure core + compare writes
 │                                 (split into C1/C2 if PHASE-05 runs long)
 └─ charter D  PHASE-07            value verbs, freeze check, Codex review
                                   halt → morning report → /audit (human)
```

Each charter is a fresh `sub-orchestrator` (Opus) driving quotient pi workers
(`/pi-orchestrate`). Execution is serial in plan order: PHASE-07's freeze
check reads every slice commit, so nothing may run beside it. Main worktree,
no dispatch.

## Mechanisms and models

| role | who | used for |
|---|---|---|
| seat | fresh Claude session, `/super-orchestrator` | PHASE-01, charters, hand-back reading, escalation, morning report |
| sub-orchestrator | agent `sub-orchestrator` (Opus) | `/phase-plan`, briefs, verification that must be its own, commits, notes |
| pi `implement` | deepseek-flash, write | code, fixtures, mechanical edits, golden regeneration |
| pi `judgement` / `research` | deepseek-flash, read | phase-sheet first draft, first-pass review, golden-diff triage |
| Sonnet `capsule-worker` | Claude | contract tests transcribed from criteria with negative controls (listed per phase below); a pi task failed twice |
| Opus `capsule-worker` | Claude | a failure two attempts missed; an in-envelope design adaptation |
| Codex (strong tier, effort high) | `codex:ask` | one code review over PHASE-05..07 (charter D) |

pi output is evidence (tier 5): the sub-orchestrator reviews every `write`
diff and runs the gate itself.

## PHASE-01 — REV (attended)

- **Do:** create one REV (`doctrine revision new`), `doctrine link` it to
  SL-288, add one `modify` row per entity (ADR-015, SPEC-024, REQ-344,
  PRD-011) and one `create` row for the new SPEC-024 requirement
  (`doctrine revision change add`). Write the before/after excerpts in the
  REV prose, one per sec-5 table row. Pattern: REV-024
  (`doctrine show REV-024`).
- **Who:** the seat writes the doctrine state. A Sonnet worker may draft the
  excerpts from `doctrine show ADR-015 / SPEC-024 / REQ-344 / PRD-011` plus
  design sec-5; the seat checks them against PHASE-01/VA-1.
- **Wrong if:** the order excerpt differs from sec-5's quote by a character;
  REV-024's anti-laundering text is paraphrased; a second `modify` row per
  entity is attempted (the CLI refuses it — `src/revision.rs` OQ-1).
- **Gate:** present the REV to the user (what they accept: the new order,
  the §5 explain contract, the new elicit requirement, SL-217 D15
  superseded). On a plain "approved", run `doctrine revision approve`
  citing their reply. **Do not apply** — `/reconcile` applies it.
- Then the user may leave; the rest runs unattended.

## Charter A — PHASE-02 (one value ladder)

- **Red first:** `iss547_equal_pair_with_priors_resolves_to_priors` must fail
  on the old ladder before `value_rung` lands. Sonnet writes it plus the
  caller-contract and reason-payload tests (exact expected values; score
  halves in `graph.rs`, reasons in `surface.rs`). pi implements
  `ValueRung`/`value_rung` and rewires both readers.
- **Watch:** the existing test
  `effective_raw_value_provenance_chain_authored_over_projected_over_gauge_over…`
  (`src/priority/graph.rs`) pins the old order — update it and note it
  (EX-2). `gauge_fed_burndown_golden` will likely move.
- **Goldens:** `tests/e2e_priority_golden.rs` and the in-file goldens move.
  pi `judgement` drafts the per-row attribution (direct / derived /
  positional, naming the direct mover); the sub-orchestrator checks each
  row and writes `notes.md` § Golden attribution — PHASE-02. An unexplained
  row is a defect, not a regeneration.
- **Interrupt if:** scores move in an anchored component, or a claim-backed
  item changes value (C-08 says unchanged).

## Charter B — PHASE-03 + PHASE-04 (elicit)

- **PHASE-03:** pi does the `channels::rankable` refactor (five live sites,
  incl. `findings.rs` `frontier_order_of`) — mechanical; VA-1 grep with the
  positive control. Sonnet writes `terminal_evidence_still_determines_live_pair`
  (the subtle one: terminal rows must stay in the verdict system) and
  `terminal_target_never_offered` through `build_elicit_inputs`. The terminal
  pool filter lives only in the shell (RV-436 F-5).
- **PHASE-04:** state rule is ~10 lines; the proofs are the work. Sonnet
  writes the per-kind state witnesses, the mixed-conflict fixture and the
  e2e render/JSON assertions (`tests/e2e_compare_elicit.rs`). pi does the
  `ClaimTier` map, `claim_tier_label` and footer text.
- **Goldens:** attribute each moved row to a sec-4 rule (or jointly with a
  PHASE-02 mover). Live-corpus VA-2: run `compare elicit` and `--json`,
  paste into notes.
- **Interrupt if:** the band needs `next`'s delivery order (it must not), or
  the demote-knob pool changes.

## Charter C — PHASE-05 + PHASE-06 (disclosure core, compare writes)

- **PHASE-05 (pure):** Sonnet writes the fixtures for cycle split, estimate
  row superseding a value anchor, and withdraw-revives (they need exact
  supersession chains); pi implements `component_entities` (reusing the
  private helpers), `touched_subjects`, `gauge_members`. `gauge_members`
  must call `resolve_value_reason` — VA-1 reads it.
- **PHASE-06 (shell):** the heaviest phase. Order of work:
  1. `pipeline_from_scan` seam in `graph.rs`; `load_comparison_pipeline`
     calls it (VA-3 follows both callers).
  2. `GaugeCheck { read, disclose }` in `compare.rs`; `disclose` returns
     lines.
  3. Wire `compare record` / `compare withdraw`; `validate_supersedes` and
     withdraw's target resolution reuse the GaugeCheck sessions.
  4. e2e in `tests/e2e_value_claims.rs`: the RV-434 F-4 probe **with its
     readable-superseder control** (Sonnet — this is the routed blocker), the
     stream-order check, and the incomplete empty form.
- **Interrupt if:** the disclosure needs `load_comparison_pipeline_for_root`
  or edits `claims.rs` / `resolve.rs` / `render.rs` (frozen, sec-6), or a
  write path would gain a new failure mode (C-32).

## Charter D — PHASE-07 (value verbs) and review

- `record_anchor` / `record_tombstones` return the session; the estimate
  callers (`facet.rs` estimate set/pin/clear) supply their own sessions and
  change nothing else (EX-9 — diff-check it).
- Wire `value set`, `value pin` (fresh / --supersedes / --retire),
  `value clear`. EX-8: a failed entity scan never blocks a value write.
- Freeze check (VA-1): `git diff <plan-commit>..HEAD` over the sec-6 paths;
  inspect every `project.rs` / `graph.rs` hunk against the protected bodies.
  The plan commit is `58704ccb0`.
- **Codex review** (strong tier, effort high): open
  `doctrine review new --facet code-review --target SL-288 --raiser codex`
  over the PHASE-05..07 diff; brief on design sec-3, STD-003, DEC-424, the
  read-once invariant and the degraded-read table. Dispose per `/feedback`;
  fix-now items repaired in-charter; the rest go to backlog or the autonomy
  log for `/audit`.
- Live witness VA-2: `doctrine explain IMP-431`.

## Every phase

- `/phase-plan` first: pi `research` drafts the runtime sheet from the phase's
  plan entry and its governing ledger rows (quotes copied verbatim); the
  sub-orchestrator corrects it. Flip `in_progress` → TDD red/green/refactor →
  `doctrine slice verify-vt 288` → `doctrine check gate` → record the gate run
  in notes → flip `completed` → one path-limited commit
  `feat(SL-288): PHASE-NN …` (`git commit <paths>`, never pathless).
- Focused tests: `cargo test --bin doctrine <filter>` (not `--lib`); e2e:
  `cargo test --test <file>`. The host gate is authoritative.
- Each code phase ends with the oracle VA: every new test states expected
  output directly, never by comparing two outputs of the code under test.
- Lint as you go (`doctrine check quick`); `cargo fmt`.

## Envelope specifics (beyond /super-orchestrator's defaults)

- **Decide:** fixture design, test placement fixes, helper names, splitting
  a phase (append ids), adjusting a VT's `test_file`/`keywords` (log it).
- **Defer:** `load_comparison_pipeline_for_root` diagnostics (ISS-492),
  demote-knob prior-only sizing (ISS-549), rater-tier marker (IMP-537) —
  all out of scope.
- **Interrupt:** any change to DEC-422/423/424 behaviour; a score change
  outside the attributed causes; estimate-verb output changing; widening
  disclosure to estimate verbs (RV-435 F-14, tolerated by design).

## State at handover

- Plan locked at `e82aad5e0`. Plan reviews done: RV-435 (Codex,
  commitments, 17 verified, F-14 tolerated) and RV-436 (Opus, sequencing,
  9 verified). RV-434 done; its F-4 probe lives on PHASE-06/EX-7.
- Phase sheets materialised (`doctrine slice phases 288`); slice status
  `ready`. `doctrine check plan 288` passes.
- No REV yet; no code yet.
