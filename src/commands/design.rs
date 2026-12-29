// SPDX-License-Identifier: GPL-3.0-only
//! `doctrine design` — the persistence shell for CLI-managed design runs
//! (SL-233 PHASE-03, design §5.2/§5.3).
//!
//! ADR-001 tier **command**: everything impure lives here — the clock-free run
//! UID, the digests, the reads and the atomic writes — and
//! [`crate::design_run`] stays a leaf with crate out-degree zero. The pure core
//! is handed facts ([`design_run::run::DerivedInput`]) and hands back a
//! validated candidate; this module decides *when* bytes hit the disk and in
//! what order.
//!
//! # DEC-092's three rules, and why they are three
//!
//! The snapshot's monotonic revision guards runtime writers against each other
//! and structurally cannot see the authored tier, so the **authored watermark**
//! — the fingerprint of `design.md` as Doctrine last left it — guards that tier
//! separately.
//!
//! 1. **Ordinary mutation entry-refuses divergence.** `start`, ordinary `apply`
//!    and `materialise` fingerprint `design.md` on entry and refuse when it
//!    differs from the watermark, rather than clearing another gate against
//!    prose the snapshot no longer describes. An absent `design.md` before first
//!    materialisation is *cold*, not divergent; absent after it is divergent.
//! 2. **Re-adopt is the sole lawful crossing, and it is a protocol, not a
//!    bypass.** [`design_run::run::apply`]'s adoption path is exempt from rule 1
//!    only through the §5.5 admission path, and the watermark re-baselines only
//!    after the candidate validates in full.
//! 3. **The pre-write check narrows the window; it does not close it.**
//!    [`recheck_watermark_before_write`] re-reads and re-fingerprints immediately
//!    before the snapshot write. The comparison basis differs by class and the
//!    difference is load-bearing ([`PreWriteBasis`]): a rule-2 re-adoption
//!    compares against the fingerprint it was *admitted on*, never against the
//!    watermark it exists to replace — that conflation is F-20's self-refusal.
//!
//! The shape is borrowed from [`crate::review`]'s `with_turn` /
//! `with_turn_hooked`, which runs the same entry-then-pre-write comparison for
//! the review ledger. DEC-092 states in writing why the borrowing is **partial**:
//! `with_turn` holds a writer lock and hashes the very file it atomically
//! replaces, whereas a design run hashes `design.md` while writing a runtime
//! snapshot, a checkpoint journal, and possibly an authored record. That is why
//! the guarantee here is stated as **the run does not advance** rather than as
//! `with_turn`'s stronger, and for `with_turn` entirely true, no-write claim:
//! effects ordered before the snapshot under DEC-083/DEC-086 remain, and remain
//! recoverable through the submission-keyed journal without duplication.
//!
//! # Where a submission can still be refused (DEC-250)
//!
//! [`apply`] refuses everything it can before [`execute_mint`] runs, and that is
//! now a property of the ordering rather than of which predicates happen to
//! exist. Parse, the contract walk, admission, the entry watermark check,
//! `plan_checkpoints` (SL-249 D5), pass 1 over the whole pure core, and
//! [`refuse_unresumable_mints`] over the whole mint batch (SL-259 PHASE-06) all
//! run first.
//!
//! Pass 2 re-runs the same `run::apply` over claimed ids instead of provisional
//! ones, so it can only refuse where pass 1 did not through a predicate that
//! reads a resolution value. There are exactly two, both structural rather than
//! observed: the resolution's key set is built by one expression for both passes
//! ([`resolution_of`]), and the only value-dependent predicate — the
//! `DESIGN_ID_BYTES` bound on a resolved record — cannot discriminate, because
//! every id a mint can claim provably fits it (see [`widest_canonical_id`]).
//!
//! **The one carve-out, and it is the whole of it.**
//! [`recheck_watermark_before_write`] reads state another process may change, and
//! runs after `execute_mint` has materialised records. No reordering reaches it;
//! `SPEC-029` prescribes it, and `DEC-100` is the precedent for stating such a
//! window rather than designing it away. Inside it the guarantee is `SPEC-029`'s
//! own and not the stronger one: **the run does not advance** — not that nothing
//! was written. Journalled effects deliberately remain and stay recoverable,
//! because the formulation promising nothing was written invites a cleanup path
//! that deletes authored knowledge, which the creation protocol forbids.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, Result};
use clap::{Subcommand, ValueEnum as _};

use crate::design_run;
use crate::design_run::Stage;
use crate::design_run::TurnEnvelope;
use crate::design_run::attestation::{
    AcceptanceAttestation, ActKind, IntentState, IntentSubject, RecoveryIntent, ReviewDisposition,
    ReviewRef,
};
use crate::design_run::config::{MapDelivery, resolve_map_delivery};
use crate::design_run::delegation::Delegation;
use crate::design_run::document::{AuthoredState, divergence_refusal, observe_watermark};
use crate::design_run::gate::ObservedFact;
use crate::design_run::ids::{DesignId, Fingerprint, IdKind};
use crate::design_run::payload_contract::{
    self, ExternContracts, ExternRegion, KeyContract, PAYLOAD_CONTRACT_POINTER, Presence,
    SelectedKeys, SelectorTable, TokenSource, UnknownKeys, WireType,
};
use crate::design_run::render::envelope::{
    self, Detail, OutstandingBySeverity, RunSelection, SkippedSnapshot, TitleLookup,
};
use crate::design_run::render::tree::{self, TREE_COMMAND, TreeStyle};
use crate::design_run::run::{
    Admission, Applied, Crossing, DerivedInput, ObservedReview, Resolution,
};
use crate::design_run::snapshot::{self, CheckpointGroup, DesignSnapshot};
use crate::design_run::submission::{
    ApplyRequest, CreateRecord, Declaration, DelegationAct, DischargeClaim, Dispose,
    SubmissionEnvelope, WireFacetValue,
};
use crate::relation::{RelationEdge, RelationLabel, Role};

// ── Named constants (STD-001) ─────────────────────────────────────────────

/// The authored design document, under the slice's authored tree.
///
/// SL-246 `EX-2`: the name and the path now live in `crate::slice`, beside the
/// `SLICE_DIR` layout they complete and beside `slice::design_document`, the
/// verbatim reader `design show` renders. Re-exported here so this module's eight
/// message sites keep one spelling (STD-001).
use crate::slice::{DESIGN_DOC, design_doc_path};
// The stable section marker `materialise` writes and re-adoption addresses is
// `design_run::document::MARKER_OPEN`/`MARKER_CLOSE`, single-sourced beside the
// grammar that recognises it (STD-001). This module never re-spells it.
/// The run UID prefix — a design run, not a slice or a record.
const RUN_UID_PREFIX: &str = "dr-";
/// The `--input` value that means "read the payload from stdin", following the
/// sentinel `memory record --body` established.
const STDIN_SENTINEL: &str = "-";
/// The id a `create` disposition is validated against **before** one is claimed.
/// Never written anywhere: the provisional candidate is discarded (see [`apply`]).
const PROVISIONAL_RECORD_ID: u32 = 0;
/// What the DEC-088 acceptance digest joins its bound facts with.
const ACCEPTANCE_BINDING_SEPARATOR: &str = "\u{1f}";
/// What a projected governance edge joins its three fields with (SL-244 EX-10).
/// Safe as a separator because no field can contain it: a `RelationLabel` and a
/// `Role` are closed vocabularies, and a target is a single authored ref.
const GOVERNANCE_EDGE_SEPARATOR: &str = " ";
/// What a projected governance edge carrying no role writes in the role field.
const GOVERNANCE_EDGE_NO_ROLE: &str = "-";
/// What a lock rests on, said out loud (SL-233 PHASE-12 EX-5, design R12).
///
/// v1 trusts a cooperative agent: the acceptance attestation is that agent's
/// attributed, auditable claim that the user accepted the design — it is **not**
/// independent authentication of a human act. Stated here, once, so the surface
/// carries the limit rather than the design document alone.
const LOCK_ACCEPTANCE_DISCLOSURE: &str = "locked on an auditable agent claim of user acceptance — not authenticated proof of a human act";
/// The contract an exported assignment carries, said out loud (SL-233 PHASE-10
/// `EX-1`/`EX-2`, DEC-068).
///
/// The assignment is emitted where it is *created*, the way the lock discloses
/// what it rests on where the lock is taken. It is self-contained on purpose: a
/// fresh session holding these lines needs nothing else to work the obligation —
/// and needs to be told, in the same breath, that it may propose and may not
/// write.
const ASSIGNMENT_CONTRACT: &str = "propose back with a `delegation` act of `propose` carrying `by`, `summary` and any `declare`; a proposal may carry nothing that writes — the coordinator applies what it accepts";
/// `design apply`'s summary line, hoisted out of the doc comment it used to be so
/// the long help can splice the payload-contract address beside it without a
/// second copy of either (STD-001, SL-251 `sec-6`).
///
/// **No trailing full stop**, deliberately: `clap_derive` strips one from a doc
/// comment but not from an explicit `about`, so the period would be a visible
/// one-character change to `doctrine design --help`'s Commands row.
const APPLY_ABOUT: &str = "Validate and apply one sparse idempotent mutation";
/// The context a `design adopt --diff` hunk carries either side of a change
/// (`SL-261` PHASE-04 `EX-2`, design `sec-2` *Report*): the conventional
/// unified-diff radius of three lines. Named because the number is a rendering
/// decision, not a detail buried in a call chain (STD-001).
const DIFF_CONTEXT_LINES: usize = 3;

// ── CLI surface ───────────────────────────────────────────────────────────

/// The design-run verbs (design §5.2).
///
/// Every read below is a **rendering of one [`design_run::TurnEnvelope`]**
/// (DEC-064) — never a second model. The shell's job is to choose a rendering
/// and hand over bytes; the bounds are applied before it ever sees the value.
#[derive(Subcommand, Debug)]
pub(crate) enum DesignCommand {
    /// Create a design run for a slice.
    Start(StartArgs),
    /// Read the design: the document and its knowledge block by default, or a
    /// rendering of the run's turn envelope under `--format prompt|json|status|tree`,
    /// where `--full` widens the projection.
    Show(ShowArgs),
    /// Show the whole inquiry map as a tree, for a human.
    ///
    /// `show --format tree`, except that here the slice is optional: without
    /// one, the newest open run.
    Tree(TreeArgs),
    // The third push point (SL-251 `sec-6`): the contract's ADDRESS, never its
    // body, at the verb whose payload it describes. `about` feeds the family
    // table above; `long_about` feeds the focused `design apply --help` — and
    // the pointer rides a SINGLE newline, because the About block keeps only the
    // first paragraph (`cli.rs`), so `\n\n` would render nothing.
    #[command(
        about = APPLY_ABOUT,
        long_about = format!("{APPLY_ABOUT}\nThe payload contract: {PAYLOAD_CONTRACT_POINTER}"),
    )]
    Apply(ApplyArgs),
    /// Re-enter a run with the compact projection a fresh context needs.
    Resume(ResumeArgs),
    /// Adopt `design.md` as the run's baseline — the sole lawful crossing of a
    /// document edited outside this run (`DEC-279`).
    Adopt(AdoptArgs),
    /// Render runtime sections into authored prose.
    Materialise(MaterialiseArgs),
    /// Print the payload contract `design apply` parses with.
    Contract(ContractArgs),
}

/// Which rendering `design show` emits (DEC-064, DEC-261).
///
/// **Four of the five render the turn envelope; the default renders the design
/// document.** That asymmetry is the point of DEC-261: `design show SL-NNN` is the
/// verb an agent reaches for to *read the design*, and before this it answered with
/// run state. The envelope renderings are unchanged and unrenamed — only which one
/// a bare invocation selects moved.
///
/// Among the envelope renderings **only `prompt` is budgeted.** `json`'s framing
/// overhead differs and `status` is for a human at a terminal, so neither is what
/// the token-cost claim is about — the sketch says so, and this enum is where that
/// distinction becomes operational.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum ShowFormat {
    /// The design document itself, with its knowledge block.
    #[default]
    Document,
    /// The budgeted rendering that enters an agent's context.
    Prompt,
    /// The same envelope, as a machine surface.
    Json,
    /// The same envelope, for a human at a terminal.
    Status,
    /// The whole inquiry map, for a human.
    Tree,
}

/// Which rendering of the payload contract to emit.
///
/// **Not [`ShowFormat`].** That enum's third member, `status`, is "the same
/// envelope, for a human at a terminal", and there is no per-run status to
/// render for a static document. Admitting a token the renderer must then refuse
/// is the failure this surface exists to end (`sec-6`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum ContractFormat {
    /// The rendering an agent reads.
    #[default]
    Prompt,
    /// The machine surface.
    Json,
}

/// Arguments for `design start`.
#[derive(clap::Args, Debug)]
pub(crate) struct StartArgs {
    /// The slice this run designs, e.g. `SL-233`.
    slice: String,
    /// Adopt an existing `design.md` as the run's baseline.
    #[arg(long)]
    from_design: bool,
    /// Explicit project root (default: auto-detect).
    #[arg(short = 'p', long)]
    path: Option<PathBuf>,
}

/// Arguments for `design show`.
///
/// **The flags partition over the RENDERING** (design §5.2, `D7`): `--knowledge`
/// and `--json` belong to the document, `--full` and `--known-revision` to the turn
/// envelope, and each is refused outside its own side. `--path` is outside the
/// partition **by kind, not by omission** — it selects no content and no
/// projection, and sits on every `Args` struct in this codebase. The refusals are
/// stated over the rendering rather than over how the rendering was *spelled*, so
/// they live in [`run_show`] as guards and not as clap `conflicts_with` (which
/// cannot express "conflicts with four of five values").
#[derive(clap::Args, Debug)]
pub(crate) struct ShowArgs {
    /// The slice, e.g. `SL-233`.
    slice: String,
    /// Project changes since this revision (default: the previous revision).
    /// Requires `--format prompt|json|status|tree`.
    #[arg(long)]
    known_revision: Option<u64>,
    /// Widen the turn envelope's projection: the caps lift and the output may
    /// scale with the run. Requires `--format prompt|json|status|tree`.
    #[arg(long)]
    full: bool,
    /// Compose the design document's inbound knowledge block at this level.
    ///
    /// The level type, its tokens and its error text are single-sourced on
    /// [`crate::knowledge::KnowledgeLevel`] — `inspect` declares the same flag with
    /// the same idiom (`commands/cli.rs`), and a second spelling would breach
    /// STD-001.
    #[arg(
        long,
        value_parser = crate::knowledge::KnowledgeLevel::from_str,
        default_value_t = crate::knowledge::KnowledgeLevel::default()
    )]
    knowledge: crate::knowledge::KnowledgeLevel,
    /// Emit the design document as JSON.
    ///
    /// A different axis from `--format`: that one names *what* is rendered, this
    /// one *how* the document rendering is encoded. They are deliberately NOT
    /// collapsed the way `inspect` collapses them — `--format json` here is an
    /// envelope rendering that predates this flag.
    #[arg(long)]
    json: bool,
    /// Which rendering to emit (default: the design document).
    #[arg(long, value_enum, default_value_t = ShowFormat::default())]
    format: ShowFormat,
    /// Explicit project root (default: auto-detect).
    #[arg(short = 'p', long)]
    path: Option<PathBuf>,
}

/// Arguments for `design tree`.
///
/// **The one difference from `design show --format tree`: the slice is
/// optional.** Without one, the tree is the newest open run in the state tier,
/// and the header says how it was chosen (`DEC-305`). `design show` keeps its
/// required slice — it is the verb agents call, and an agent names its run.
#[derive(clap::Args, Debug)]
pub(crate) struct TreeArgs {
    /// The slice, e.g. `SL-233` (default: the newest open design run).
    slice: Option<String>,
    /// Explicit project root (default: auto-detect).
    #[arg(short = 'p', long)]
    path: Option<PathBuf>,
}

/// Arguments for `design resume`.
///
/// The happy path is `doctrine design resume SL-NNN` and nothing else. All three
/// optional flags **add** something — an explicit assumption check, or a
/// change-only projection — and none is ever required addressing.
#[derive(clap::Args, Debug)]
pub(crate) struct ResumeArgs {
    /// The slice, e.g. `SL-233`.
    slice: String,
    /// Assert the run you think you are resuming. A mismatch is refused rather
    /// than silently resumed against a different run.
    #[arg(long)]
    run: Option<String>,
    /// Project changes since this revision instead of since the previous one.
    #[arg(long)]
    known_revision: Option<u64>,
    /// Declare a prompt fragment you already hold, so resume reports whether the
    /// run agrees rather than re-sending it.
    #[arg(long)]
    known_fragment: Vec<String>,
    /// Declare a stage boundary's contracts you already hold, by the edge's own
    /// name (e.g. `drafting-reviewing`), so resume sends the headers without the
    /// narratives. Repeatable; one declaration names a whole edge's block,
    /// because edge-grained delivery is what a contract receipt is.
    ///
    /// Bare, with no digest, unlike a fragment receipt: a contract is a pure
    /// function of the binary, so there is nothing within a run's life for a
    /// digest to detect.
    #[arg(long)]
    known_contracts: Vec<String>,
    /// Explicit project root (default: auto-detect).
    #[arg(short = 'p', long)]
    path: Option<PathBuf>,
}

/// Arguments for `design apply`.
#[derive(clap::Args, Debug)]
pub(crate) struct ApplyArgs {
    /// The slice, e.g. `SL-233`.
    slice: String,
    /// The payload: a JSON object, a path to one, or `-` for stdin.
    #[arg(long)]
    input: String,
    /// Explicit project root (default: auto-detect).
    #[arg(short = 'p', long)]
    path: Option<PathBuf>,
}

/// Arguments for `design adopt`.
///
/// `MaterialiseArgs` plus three flags: `--expect` names the fingerprint the
/// caller reviewed, `--dry-run` computes the report and writes nothing, and
/// `--diff` appends a hunk per changed section.
#[derive(clap::Args, Debug)]
pub(crate) struct AdoptArgs {
    /// The slice, e.g. `SL-233`.
    slice: String,
    /// Assert the whole-document fingerprint you reviewed. Without it the basis
    /// is the fingerprint read at entry, so a bare `adopt` takes what is on disk
    /// at that moment.
    #[arg(long)]
    expect: Option<String>,
    /// Compute and print the report; write nothing.
    #[arg(long)]
    dry_run: bool,
    /// Append a unified diff per changed section.
    #[arg(long)]
    diff: bool,
    /// Explicit project root (default: auto-detect).
    #[arg(short = 'p', long)]
    path: Option<PathBuf>,
}

/// Arguments for `design materialise`.
#[derive(clap::Args, Debug)]
pub(crate) struct MaterialiseArgs {
    /// The slice, e.g. `SL-233`.
    slice: String,
    /// Explicit project root (default: auto-detect).
    #[arg(short = 'p', long)]
    path: Option<PathBuf>,
}

/// Arguments for `design contract`.
///
/// `--format` **alone**: no positional slice and no `-p/--path`. The contract is
/// a property of the binary, not of a run, so there is no root to resolve
/// (`sec-6`).
///
/// `Copy`, unlike its siblings: each of those owns a `String` slice reference
/// and a `PathBuf` root that its handler consumes, while this one holds a single
/// enum token and consumes nothing. Deriving it keeps the dispatch arm the same
/// shape as every other arm rather than singling this verb out with a borrow.
#[derive(clap::Args, Clone, Copy, Debug)]
pub(crate) struct ContractArgs {
    /// Which rendering of the payload contract to emit.
    #[arg(long, value_enum, default_value_t = ContractFormat::Prompt)]
    format: ContractFormat,
}

/// Route a design verb. `color` is the resolved global `--color`.
pub(crate) fn dispatch(command: DesignCommand, color: bool) -> Result<()> {
    match command {
        DesignCommand::Start(args) => run_start(args),
        DesignCommand::Show(args) => run_show(args, color),
        DesignCommand::Tree(args) => run_tree(args, color),
        DesignCommand::Apply(args) => run_apply(args),
        DesignCommand::Adopt(args) => run_adopt(args),
        DesignCommand::Resume(args) => run_resume(args),
        DesignCommand::Materialise(args) => run_materialise(args),
        DesignCommand::Contract(args) => run_contract(args),
    }
}

// ── paths, reads, writes ──────────────────────────────────────────────────

/// Resolve the project root from the optional path argument.
fn resolve_root(path: Option<PathBuf>) -> Result<PathBuf> {
    crate::root::find(path, &crate::root::default_markers())
}

/// The slice id a `SL-233`/`233` reference names.
fn slice_id(reference: &str) -> Result<u32> {
    crate::listing::parse_ref(crate::kinds::SL, "a slice", reference)
}

/// The authored bytes, or `None` when the document is absent.
fn read_design_doc(root: &Path, slice: u32) -> Result<Option<String>> {
    let path = design_doc_path(root, slice);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

/// The fingerprint of the authored document as Doctrine reads it *now*.
fn read_authored_fingerprint(root: &Path, slice: u32) -> Result<Option<Fingerprint>> {
    Ok(read_authored(root, slice)?.fingerprint)
}

/// The watermark derivation, single-sourced: the paths that read-then-hash and
/// the paths that hash bytes already in hand must not spell it twice (STD-001).
fn authored_fingerprint(text: &str) -> Fingerprint {
    Fingerprint::new(crate::git::sha256(text.as_bytes()))
}

/// Every marker-addressed section Doctrine reads out of `design.md` — the section
/// map a re-adoption **derives** from the document, with the bodies it adopts.
///
/// The decomposition itself lives in [`design_run::document`], beside the
/// renderer it inverts, and so does the FIXED ORDER of the seven §5.5 checks:
/// this seam surfaces the refusal it returns rather than deciding anything. It
/// used to swallow it (`unwrap_or_default`), so a document the grammar could not
/// decompose yielded no digests and the adoption refused with a generic refusal
/// — the right outcome by the wrong name, and a name a user cannot act on.
///
/// `held` makes the run-aware rows decidable: the document's marker set is
/// compared against the run's sections here, so a legal-but-unheld marker is
/// refused rather than silently adopted.
fn authored_sections(
    text: &str,
    held: &std::collections::BTreeSet<DesignId>,
) -> Result<std::collections::BTreeMap<DesignId, design_run::run::AuthoredSection>> {
    Ok(design_run::document::parse(text, Some(held))
        .map_err(|refused| refusal(&refused))?
        .into_iter()
        .enumerate()
        .map(|(position, section)| {
            let fingerprint = Fingerprint::new(crate::git::sha256(section.body.as_bytes()));
            (
                section.id,
                design_run::run::AuthoredSection {
                    position,
                    body: section.body,
                    fingerprint,
                },
            )
        })
        .collect())
}

/// Read the snapshot, refusing when there is no run to speak of.
fn read_snapshot(root: &Path, slice: u32) -> Result<DesignSnapshot> {
    let path = crate::state::design_snapshot_path(root, slice);
    let text = std::fs::read_to_string(&path).with_context(|| no_run_here(root, slice, &path))?;
    snapshot::parse(&text).with_context(|| format!("parse {}", path.display()))
}

/// What to tell a caller who reached for a run that is not there.
///
/// Two different situations wear one symptom, and the authored tier tells them
/// apart: no `design.md` is a run that was never started, while a `design.md`
/// standing beside a missing snapshot is **runtime loss** — the snapshot tier is
/// gitignored and disposable by design, so this is an ordinary event, not a
/// corruption.
///
/// The second names `start --from-design` and says plainly what it is
/// (DEC-057/DEC-084, `EX-5`/`EX-6`): semantic **reconstruction** from authored
/// prose and linked knowledge, a NEW run, and weaker than exact resume, which
/// depended on the file that is gone. Doctrine will not quietly reconstruct
/// procedural history it cannot support — but leaving the caller stuck with
/// `design start`, which refuses outright while a `design.md` exists, would be
/// its own kind of dishonesty.
///
/// It lives here rather than in `run_resume` because absence is a property of
/// the run, not of the verb that asked: `show` and `apply` reach the same wall.
fn no_run_here(root: &Path, slice: u32, path: &Path) -> String {
    let base = format!("no design run for slice {slice:03} at {}", path.display());
    if design_doc_path(root, slice).exists() {
        return format!(
            "{base} — the runtime snapshot is gone but {DESIGN_DOC} is still here, so this \
             is runtime loss, not a missing run. `doctrine design start {} --from-design` \
             RECONSTRUCTS a new run from the authored prose and linked knowledge: a new run \
             uid, and weaker than exact resume, which needed the snapshot. No attestation, \
             receipt or gate clearance is inferred — plain resume never reconstructs them",
            slice_ref(slice)
        );
    }
    format!("{base} — run `doctrine design start` first")
}

/// Write the snapshot atomically (`fsutil::write_atomic`'s sibling replacement —
/// the existing helper, not a second writer).
fn write_snapshot(root: &Path, slice: u32, value: &DesignSnapshot) -> Result<()> {
    let path = crate::state::design_snapshot_path(root, slice);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    crate::fsutil::write_atomic(&path, snapshot::to_toml(value)?.as_bytes())
}

/// The checkpoint journal — the same [`design_run::snapshot::CheckpointGroup`]
/// the snapshot carries, stored in its own file because DEC-083/DEC-086 order it
/// *before* the snapshot and it must survive a snapshot that never lands.
fn read_journal(root: &Path, slice: u32) -> Result<design_run::snapshot::CheckpointGroup> {
    let path = crate::state::design_journal_path(root, slice);
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(|| format!("parse {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(design_run::snapshot::CheckpointGroup::default())
        }
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

/// Replace the journal atomically. The only writer of that file.
fn store_journal(root: &Path, slice: u32, journal: &CheckpointGroup) -> Result<()> {
    let path = crate::state::design_journal_path(root, slice);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    crate::fsutil::write_atomic(&path, toml::to_string(journal)?.as_bytes())
}

/// Upsert one intent, keyed by `(submission, subject)`.
///
/// Keyed by submission and not by subject alone, so a retry of the same
/// submission finds *its own* intent and resumes it rather than writing a second
/// one (DEC-086).
fn journal_intent(root: &Path, slice: u32, intent: &RecoveryIntent) -> Result<()> {
    let mut journal = read_journal(root, slice)?;
    journal.intents.retain(|held| {
        held.submission() != intent.submission() || held.subject() != intent.subject()
    });
    journal.intents.push(intent.clone());
    store_journal(root, slice, &journal)
}

/// The journalled intent for `(submission, subject)`, if this submission has
/// been here before.
fn journalled_intent(
    root: &Path,
    slice: u32,
    submission: &str,
    subject: &IntentSubject,
) -> Result<Option<RecoveryIntent>> {
    Ok(read_journal(root, slice)?
        .intents
        .into_iter()
        .find(|held| held.submission() == submission && held.subject() == subject))
}

/// Journal any candidate intent the shell did not already journal itself — the
/// note-bearing and pre-resolved forms, which ask for no authored effect and so
/// have no six-step execution of their own.
///
/// They land at [`IntentState::Journalled`], not `Complete`: the snapshot that
/// completes them has not been written yet, and a journal claiming an effect
/// landed before it did is the one state recovery cannot recover from.
fn write_journal(root: &Path, slice: u32, candidate: &DesignSnapshot) -> Result<()> {
    let mut journal = read_journal(root, slice)?;
    let mut added = false;
    for intent in &candidate.checkpoint.intents {
        let known = journal.intents.iter().any(|held| {
            held.submission() == intent.submission() && held.subject() == intent.subject()
        });
        if !known {
            let mut fresh =
                RecoveryIntent::journalled(intent.submission(), intent.subject().clone());
            if let Some(record) = intent.reserved_record() {
                fresh = fresh.reserving(record);
            }
            journal.intents.push(fresh);
            added = true;
        }
    }
    if !added {
        return Ok(());
    }
    store_journal(root, slice, &journal)
}

/// DEC-086 step 6's second half: the snapshot carries the canonical disposition,
/// so every intent this submission journalled is now complete.
fn complete_journal(root: &Path, slice: u32, submission: &str) -> Result<()> {
    let mut journal = read_journal(root, slice)?;
    let mut changed = false;
    for intent in &mut journal.intents {
        if intent.submission() == submission && intent.state() != IntentState::Complete {
            *intent = intent.clone().reaching(IntentState::Complete);
            changed = true;
        }
    }
    if !changed {
        return Ok(());
    }
    store_journal(root, slice, &journal)
}

/// The `[design] map_delivery` choice, resolved before any write so a malformed
/// entry refuses the verb rather than silently selecting a default (`DEC-309`).
fn map_delivery(root: &Path) -> Result<MapDelivery> {
    resolve_map_delivery(crate::dtoml::load_design_entry(root)?.as_ref())
}

/// A slice's canonical reference, `SL-NNN`.
fn slice_ref(slice: u32) -> String {
    crate::listing::canonical_id(crate::kinds::SLICE_KIND.prefix, slice)
}

/// Emit lines without tripping the crate's `print_stdout` denial.
fn emit(lines: &[String]) -> Result<()> {
    let mut out = std::io::stdout().lock();
    for line in lines {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

// ── the authored watermark ────────────────────────────────────────────────
//
// `AuthoredState`, `observe_watermark` and the refusal sentence live in
// `design_run::document` beside the renderer the watermark guards (DEC-292): a
// read model must be able to ask whether `design.md` diverged, and the leaf is
// the only layer every read can reach. `refuse_authored_divergence` below keeps
// this module's call sites and wraps the core's sentence.

/// The rule-1 entry check every ordinary mutating verb runs.
///
/// `slice` is the run's own id, so the remedy names the verb's real argument
/// rather than a placeholder (`SL-261` `EX-3`).
fn refuse_authored_divergence(
    run: &DesignSnapshot,
    observed: Option<&Fingerprint>,
    slice: u32,
) -> Result<()> {
    let state = observe_watermark(run, observed);
    let slice_ref = slice_ref(slice);
    if let Some(sentence) = divergence_refusal(&state, &slice_ref) {
        anyhow::bail!("{sentence}");
    }
    Ok(())
}

/// What the pre-write re-check compares against (DEC-092 rule 3, RV-315 F-20).
///
/// Named in the type rather than selected by a boolean, because the two classes
/// compare against genuinely different things: a rule-2 re-adoption exists
/// *because* the bytes diverged from the watermark, so checking it against the
/// watermark would make every valid adoption refuse itself.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PreWriteBasis {
    /// Rule-1 verbs: the watermark the run has been operating against.
    Watermark(Option<Fingerprint>),
    /// A rule-2 re-adoption: the exact fingerprint it was admitted on.
    AdmittedAt(Fingerprint),
}

/// Re-read and re-fingerprint `design.md` immediately before the snapshot write,
/// and abandon the write if the bytes moved since they were observed.
///
/// The guarantee this buys is **the run does not advance** — no snapshot, no
/// stage or gate movement. It is not a claim about the journal: Doctrine holds no
/// lock against a human editor, so an edit landing between this comparison and the
/// atomic rename is not caught by *this* invocation.
///
/// Whether it is caught at all depends on which file the write replaced, and the
/// distinction is easy to get wrong. Where the bytes hashed are not the bytes
/// replaced (a runtime-snapshot write), `design.md` still holds the other writer's
/// edit afterwards, so rule 1 refuses at the next entry — delayed detection, never
/// silent acceptance. Where they ARE the same file (`materialise`), the rename
/// destroys the edit, the read-back matches, and nothing is left for any later
/// check to see: that lost-update window is **consciously tolerated** for v0.0.1
/// (DEC-100). Do not read this comment as promising detection there.
fn recheck_watermark_before_write(root: &Path, slice: u32, basis: &PreWriteBasis) -> Result<()> {
    let observed = read_authored_fingerprint(root, slice)?;
    let expected = match basis {
        PreWriteBasis::Watermark(watermark) => watermark.clone(),
        PreWriteBasis::AdmittedAt(fingerprint) => Some(fingerprint.clone()),
    };
    if observed == expected {
        return Ok(());
    }
    anyhow::bail!(
        "{DESIGN_DOC} changed underneath this invocation — a hand-edit landed in the \
         pre-write window, so the run does not advance (no snapshot, no stage or gate \
         movement). Re-read the document and resubmit; any effect already journalled \
         remains and resumes under the same submission id."
    )
}

/// Re-baseline the watermark to the bytes the run now stands on. The only
/// routes here are a materialisation (Doctrine wrote them) and a validated
/// re-adoption (the document's bodies were parsed and seated).
fn rebaseline_watermark(candidate: &mut DesignSnapshot, fingerprint: Option<Fingerprint>) {
    candidate.authored.watermark = fingerprint;
}

// ── the hooked seam ───────────────────────────────────────────────────────

/// The pre-write window as an injectable closure. In production it is a no-op;
/// a unit test injects a hand-edit here to fire deterministically, without
/// threads, in the exact window rule 3 must catch. Modelled on
/// `review.rs`'s `MidTurnHook` (DEC-092 cites that seam).
type PreWriteHook<'a> = &'a dyn Fn();

// ── DEC-086's six steps, and the fault seam that makes them testable ──────

/// The six DEC-086 steps, in order — a closed vocabulary with ONE owner
/// (STD-001), so the fault token, the doc and the call sites cannot drift.
///
/// Step 2 is the id **claim** and step 3 is the id **journal**, and the gap
/// between them is the whole recoverability argument: a crash before step 3 can
/// leave an empty or partial reservation but cannot leave an authored record
/// nobody can name, and from step 3 onward the journal names the exact target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckpointStep {
    /// 1 — persist the checkpoint intent, keyed by the apply submission id.
    IntentJournal,
    /// 2 — claim a fresh canonical id through the existing reservation backend.
    IdClaim,
    /// 3 — persist the claimed canonical id in the checkpoint journal.
    IdJournal,
    /// 4 — materialise the record scaffold at that held reservation.
    RecordMaterialise,
    /// 5 — apply the requested status and legal relation edges.
    EffectsApply,
    /// 6 — persist the design snapshot with the canonical disposition.
    SnapshotPersist,
}

/// **Debug builds only**, like the fault seam it exists for. The step tokens
/// are read by exactly one caller — `design_fault_hook`, matching
/// `DOCTRINE_DESIGN_FAULT` — which is itself `#[cfg(debug_assertions)]`. In a
/// release build there is no fault hook to name a step to, so an ungated `impl`
/// is dead code and `-D unused` fails the nix build with no compile error in
/// the dev loop to warn of it.
#[cfg(debug_assertions)]
impl CheckpointStep {
    /// The token each step is named by, at the fault seam and in prose (STD-001).
    const fn as_str(self) -> &'static str {
        match self {
            CheckpointStep::IntentJournal => "intent-journal",
            CheckpointStep::IdClaim => "id-claim",
            CheckpointStep::IdJournal => "id-journal",
            CheckpointStep::RecordMaterialise => "record-materialise",
            CheckpointStep::EffectsApply => "effects-apply",
            CheckpointStep::SnapshotPersist => "snapshot-persist",
        }
    }
}

/// A deterministic fault point, as an injectable closure — [`PreWriteHook`]'s
/// twin, and for the same reason.
///
/// Each of the six steps calls it immediately **before** performing that step's
/// effect, so "crash before step N" is expressible without threads, without
/// timing, and without a second code path. In production it is a no-op.
type FaultHook<'a> = &'a dyn Fn(CheckpointStep);

/// The env var naming the step to crash before, e.g.
/// `DOCTRINE_DESIGN_FAULT=id-journal`.
#[cfg(debug_assertions)]
const ENV_DESIGN_FAULT: &str = "DOCTRINE_DESIGN_FAULT";

/// The exit status an injected fault dies with — distinct from an ordinary
/// refusal's 1, so a test can tell "crashed where I asked" from "refused".
#[cfg(debug_assertions)]
const FAULT_EXIT_CODE: i32 = 70;

/// The fault hook, derived from the environment. **Debug builds only.**
///
/// A crash is not an error return: nothing unwinds, no destructor runs, and no
/// cleanup path fires — which is precisely the failure DEC-086's ordering is a
/// claim about. An `Err` here would exercise the recovery paths that already
/// work; only a hard exit exercises the ones that must.
///
/// The env is read **once**, when the hook is built, so the six call sites cannot
/// observe a different answer from each other.
#[cfg(debug_assertions)]
fn injected_fault() -> impl Fn(CheckpointStep) {
    // `var_os`, not `var`: `std::env::var` is a disallowed method in this crate
    // (`src/reserve.rs`'s `env_fallback_optin` is the precedent).
    let declared = std::env::var_os(ENV_DESIGN_FAULT);
    move |step| {
        let asked = declared
            .as_deref()
            .is_some_and(|value| value == std::ffi::OsStr::new(step.as_str()));
        if asked {
            #[expect(
                clippy::disallowed_methods,
                reason = "SL-233 EX-8: this SIMULATES a crash, so it must not unwind — \
                          returning an error would exercise a different path entirely. \
                          Debug-only and env-gated; compiled out of a release binary."
            )]
            std::process::exit(FAULT_EXIT_CODE);
        }
    }
}

/// The fault hook in a release build: no env read, no branch, no surface.
#[cfg(not(debug_assertions))]
fn injected_fault() -> impl Fn(CheckpointStep) {
    |_| {}
}

/// The env var naming a file whose bytes are written over `design.md` at the
/// simulated-editor point, e.g. `DOCTRINE_DESIGN_EDIT=/tmp/foreign.md`.
#[cfg(debug_assertions)]
const ENV_DESIGN_EDIT: &str = "DOCTRINE_DESIGN_EDIT";

/// A foreign write over `design.md`, injectable at one point in
/// [`materialise`]. **Debug builds only.** [`injected_fault`]'s twin, same shape
/// and same reasons: `var_os` not `var`, env read once, release no-op.
///
/// It fires **after** the atomic rename, which is the only point a reread can
/// observe (D7-R). It is deliberately *not* placed between the pre-write re-check
/// and the rename: an edit landing there is destroyed by the rename, so there is
/// nothing left for any in-process check to see, and simulating it would assert a
/// refusal Doctrine does not perform. That window is the residual v0.0.1 tolerates.
#[cfg(debug_assertions)]
fn injected_authored_edit() -> impl Fn(&Path) -> std::io::Result<()> {
    let declared = std::env::var_os(ENV_DESIGN_EDIT);
    move |path| match declared.as_deref() {
        None => Ok(()),
        Some(source) => {
            let bytes = std::fs::read(source)?;
            #[expect(
                clippy::disallowed_methods,
                reason = "SL-233 EX-6: this SIMULATES a writer that does NOT cooperate with \
                          Doctrine, so routing it through fsutil would model the wrong actor \
                          entirely. Debug-only and env-gated; compiled out of a release binary."
            )]
            std::fs::write(path, bytes)
        }
    }
}

/// The injected-editor hook in a release build: no env read, no branch, no surface.
#[cfg(not(debug_assertions))]
fn injected_authored_edit() -> impl Fn(&Path) -> std::io::Result<()> {
    |_| Ok(())
}

// ── DEC-086: the recoverable checkpoint ───────────────────────────────────

/// What a mint places on the authored tier — the closed vocabulary (D4).
///
/// A closed enum rather than a trait object or a pair of closures, matching
/// `MaterialiseRequest`'s stated idiom: a new placement is a compiler-forced
/// variant. Each arm carries exactly what *its* mint needs, so no arm ignores a
/// field another arm requires.
enum MintKind {
    /// A knowledge record — `knowledge` owns the semantics (DEC-086).
    Knowledge {
        kind: crate::knowledge::RecordKind,
        title: String,
        slug: String,
        /// The record's `.md` prose, when the payload supplied one (SL-249).
        /// `None` for the payloads that left `body` unset — step 5 then
        /// leaves the scaffold's template prose untouched.
        body: Option<String>,
        /// The record's `[facet]` content, ALREADY VALIDATED at admission by
        /// `knowledge::plan_facet_edits` (SL-249 `D-B`).
        ///
        /// Carried rather than re-planned at step 5: a second call would be a
        /// second check, which is exactly what `EX-3` forbids. `FacetEdit` is
        /// `Clone` and holds a `&'static FacetFieldRow`, so carrying it costs no
        /// lifetime. Empty for a payload that declared no facet.
        facet: Vec<crate::knowledge::FacetEdit>,
    },
    /// The run's review pass — `review` owns the semantics (DEC-125).
    Review(crate::review::NewArgs),
}

/// How many decimal digits `value` renders as — counted rather than spelt, so
/// the bound below cannot drift from the id type it is about (`STD-001`).
const fn decimal_digits(mut value: u32) -> usize {
    let mut digits = 1;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

/// The widest canonical id any kind can claim, at compile time.
const fn widest_canonical_id(kinds: &[crate::kinds::KindRef]) -> usize {
    match kinds {
        [] => 0,
        [head, tail @ ..] => {
            // `kinds::canonical_id` is `{prefix}-{id:03}` — a prefix, one hyphen,
            // and a `u32` that `{:03}` pads but never truncates.
            let head = head.kind.prefix.len() + 1 + decimal_digits(u32::MAX);
            let tail = widest_canonical_id(tail);
            if head > tail { head } else { tail }
        }
    }
}

/// Every id a mint can claim fits the bound pass 2 checks it against — **proved
/// rather than asserted** (`DEC-250`, SL-259 PHASE-06; the form is borrowed from
/// `design_run::gate`'s `widest_condition` proof).
///
/// `run::declare_checkpoint` bounds a checkpoint's resolved record at
/// [`design_run::bounds::DESIGN_ID_BYTES`], and that is the **only** predicate in
/// `run::apply` whose verdict can differ between the provisional value pass 1
/// validates ([`MintPlan::provisional_record`]) and the claimed id pass 2
/// carries. `design.md` `sec-6` argued it away by inspection — *every pass-2
/// value is a canonical ref of at most nine bytes against a limit of 32* — which
/// is true today, and is exactly the coincidence this phase exists to replace.
/// A guarantee that survives only while nobody widens a kind prefix is not a
/// guarantee.
///
/// Proved over ALL of `KINDS` rather than over the two kinds a mint reaches, so
/// a newly mintable kind needs no edit here.
///
/// **A build-stopper, not a test**, and it defends itself. Nothing else reads
/// [`widest_canonical_id`], which the `sec-9` `R3` reading would make this as
/// fragile as `change_log`'s `EMITTABLE` proof — delete the assert, keep a green
/// build. It is not: both helpers are private `fn`s, so the repo's denied
/// `dead_code` fails `cargo check` on the orphans the moment this line goes
/// (probed, SL-259 PHASE-06 `P5`). Still: do not "clean it up".
///
/// One honest limit: `entity.rs`'s reservation midpoint re-spells the canonical
/// form as `format!("{prefix}-{name}")` rather than calling
/// `kinds::canonical_id`, so this proves the *form*, single-sourced from the
/// prefix table, and not that there is only one formatter. That duplication is
/// pre-existing and tracked separately.
const _: () =
    assert!(widest_canonical_id(crate::kinds::KINDS) <= design_run::bounds::DESIGN_ID_BYTES);

impl MintKind {
    /// The canonical prefix a provisional id of this kind carries.
    fn prefix(&self) -> &'static str {
        match self {
            MintKind::Knowledge { kind, .. } => kind.prefix(),
            MintKind::Review(_) => crate::kinds::REVIEW_KIND.prefix,
        }
    }

    /// Does DEC-086 step 5 have anything to do for this kind?
    ///
    /// A minted review has neither half: its `reviews` edge is authored by the
    /// mint itself, and its status is *derived* from its ledger rather than
    /// stored (ADR-007 D-C8), so there is no status for an acceptance to move.
    const fn has_record_effects(&self) -> bool {
        matches!(self, MintKind::Knowledge { .. })
    }
}

/// What one mint asks Doctrine to *effect* on the authored tier.
///
/// The two note-bearing dispositions are absent by construction: they produce no
/// record, so they have no six-step execution and never reach here.
enum MintEffect {
    /// Doctrine creates the entity (DEC-086 steps 2–4).
    Create(MintKind),
    /// The record exists; only steps 5–6 remain.
    Adopt { record: String },
}

/// One mint's plan: everything the six steps need, resolved against the authored
/// surface **before** any of them runs.
struct MintPlan {
    subject: IntentSubject,
    effect: MintEffect,
    /// The user's acceptance, already bound to the digest Doctrine derived.
    acceptance: Option<AcceptanceAttestation>,
    /// A digest of the payload this mint was planned from (SL-249 `D8`), for the
    /// recovery intent to journal and a retry to be held to.
    ///
    /// On `MintPlan` and not on [`MintKind`] because it is a property of the
    /// *submission* rather than of what is minted: an adoption carries one too,
    /// and the run's own review pass carries `None` because it is planned from no
    /// declaration and so has no payload that could change under it.
    payload_digest: Option<Fingerprint>,
}

impl MintPlan {
    /// The canonical ref this mint will name, as far as it is known before
    /// execution. `Adopt` already knows it; `Create` stands in a **provisional**
    /// id of the right prefix so the candidate validates against a value of the
    /// real shape — the provisional candidate is discarded and never stored.
    fn provisional_record(&self) -> String {
        match &self.effect {
            MintEffect::Create(kind) => {
                crate::listing::canonical_id(kind.prefix(), PROVISIONAL_RECORD_ID)
            }
            MintEffect::Adopt { record } => record.clone(),
        }
    }

    /// The inquiry node this mint disposes, if it disposes one. A review pass
    /// names none, which is what keeps the resolved map keyed by `DesignId`.
    const fn checkpoint(&self) -> Option<&DesignId> {
        self.subject.checkpoint()
    }

    /// The record prose the payload supplied, if any (SL-249).
    ///
    /// Lives on [`MintKind::Knowledge`], not `MintPlan` itself: a review pass
    /// mints no record and structurally has no prose to carry, so an
    /// adoption and a review both read `None` here without a field they'd
    /// otherwise have to ignore.
    fn record_body(&self) -> Option<&str> {
        match &self.effect {
            MintEffect::Create(MintKind::Knowledge { body, .. }) => body.as_deref(),
            MintEffect::Create(MintKind::Review(_)) | MintEffect::Adopt { .. } => None,
        }
    }

    /// The validated facet edits the payload declared, if any (SL-249).
    ///
    /// Lives on [`MintKind::Knowledge`] for [`record_body`](Self::record_body)'s
    /// reason exactly: a review pass mints no knowledge record and structurally
    /// has no facet, and an adoption's record already has one that this run did
    /// not declare — so both read the empty slice here rather than carry a field
    /// they would have to ignore.
    fn record_facet(&self) -> &[crate::knowledge::FacetEdit] {
        match &self.effect {
            MintEffect::Create(MintKind::Knowledge { facet, .. }) => facet,
            MintEffect::Create(MintKind::Review(_)) | MintEffect::Adopt { .. } => &[],
        }
    }
}

/// The mint DEC-125 owes on entry to `reviewing`: an `RV` reviewing the slice
/// whose design this run is.
///
/// Facet and target are derived, not declared — there is one design run per slice
/// and the pass is over that run's design, so a payload has nothing to say about
/// either. `title`, `raiser` and `responder` take `review new`'s own defaults, so
/// a minted pass and a hand-opened one are the same record shape.
fn review_pass_plan(slice: u32) -> MintPlan {
    MintPlan {
        subject: IntentSubject::ReviewPass,
        effect: MintEffect::Create(MintKind::Review(crate::review::NewArgs {
            facet: crate::review_ledger::Facet::Design,
            target: slice_ref(slice),
            phase: None,
            title: None,
            raiser: None,
            responder: None,
        })),
        // Not a user judgement: the pass opens because the run entered
        // `reviewing`, so there is nothing for an acceptance to be bound to.
        acceptance: None,
        // Nor a payload: the pass is derived from the stage move, not declared,
        // so there is nothing a retry could change under it.
        payload_digest: None,
    }
}

/// DEC-088's binding, **derived by Doctrine**: the checkpoint payload's
/// fingerprint, the disposition it declares, and the run revision current when
/// the acceptance was given.
///
/// The agent supplies the basis, never this. Rebinding an acceptance to different
/// content, a different disposition, or a later revision changes the digest, so a
/// transplanted acceptance stops matching what it claims to accept.
fn acceptance_digest(payload: &str, disposition: &str, node: &str, revision: u64) -> String {
    crate::git::sha256(
        [payload, disposition, node, &revision.to_string()]
            .join(ACCEPTANCE_BINDING_SEPARATOR)
            .as_bytes(),
    )
}

/// Resolve every checkpoint that asks for an authored effect, refusing before
/// anything is written.
///
/// Everything that can be refused is refused here: an unknown knowledge kind, an
/// underivable slug, an adoption target that does not exist or has been withdrawn
/// from the corpus (EX-4). Nothing here mutates.
///
/// **Both origins, one protocol (`EX-1`, RV-324 F-1).** An accepted proposal's
/// declarations are the coordinator's own act, and the pure core has always
/// treated them as one batch (`run.rs`'s merge). This walk used to see only
/// `request.declare`, so a *proposed* checkpoint reached the core with no shell
/// work done for it at all: a proposed `adopt` skipped [`knowledge::adoptable`]
/// and could record an adoption against a nonexistent, wrong-kind or withdrawn
/// record, while a proposed `create` never entered DEC-086's protocol and was
/// refused as unresolved. The chain here is the same idiom [`section_digests`]'s
/// caller already used for exactly the same reason, and for exactly the same
/// pair of origins.
/// The wire's facet map in `knowledge`'s own vocabulary — the ONE
/// [`WireFacetValue`] → [`crate::knowledge::RawValue`] derivation (SL-249 `D-A`).
///
/// The leaf/engine boundary ADR-001 mandates, in one place: `design_run` is a
/// leaf with crate out-degree zero and so cannot name a command-tier type, which
/// is why the wire carries its own value enum and the shell maps it. Exactly what
/// [`CreateRecord::kind`] already does with `RecordKind`, four lines lower down.
///
/// Borrows the field names; only the values are cloned.
fn raw_facet(create: &CreateRecord) -> Vec<crate::knowledge::RawEdit<'_>> {
    create
        .facet
        .iter()
        .map(|(field, value)| crate::knowledge::RawEdit {
            field: field.as_str(),
            value: match value {
                WireFacetValue::Text(text) => crate::knowledge::RawValue::Text(text.clone()),
                WireFacetValue::List(items) => crate::knowledge::RawValue::List(items.clone()),
            },
        })
        .collect()
}

/// The one externally-owned region of the payload closure, supplied from the
/// only tier where `design_run` and `knowledge` are both in scope (ADR-001,
/// `sec-3`/`sec-7`).
///
/// **Two properties below are barriers, not style, and both are what a
/// well-meaning simplifier deletes.** It *iterates*
/// [`crate::knowledge::RecordKind::ALL`] and *calls*
/// [`crate::knowledge::facet_fields`] rather than restating either, so a new
/// facet field reaches the contract with no edit in this file at all; and the
/// [`crate::knowledge::FieldShape`] map is three named arms with **no
/// wildcard**, so a new shape is a compile error here rather than a silent
/// [`WireType::Text`] that mis-describes it. A `_ =>` arm, a hand-typed kind
/// list, or a hand-typed facet-name list removes a barrier `sec-8` pin 5 is
/// sized against — pin 5 is the ladder's weakest rung *because* these carry the
/// rest.
///
/// Iterating `ALL` is deliberately **not** among them. `ALL` is hand-maintained
/// (`knowledge.rs:161`), so an eighth kind is forced into `facet_fields` by that
/// function's exhaustive match yet not into `ALL`, and this function would then
/// emit a table missing it in silence. That residue is carried by pin 5's
/// kind-set equality, whose oracle is an exhaustive match over `RecordKind`
/// written in the test and never `ALL` itself.
pub(crate) fn extern_contracts() -> ExternContracts {
    use crate::knowledge::FieldShape;

    let rows = crate::knowledge::RecordKind::ALL
        .into_iter()
        .map(|kind| SelectedKeys {
            // `as_str()` is the stored/wire discriminator's own authority
            // (STD-001) — no kind token is spelled here.
            token: kind.as_str(),
            keys: crate::knowledge::facet_fields(kind)
                .iter()
                .map(|field| KeyContract {
                    key: field.name,
                    // A facet field is addressed by its record kind's selector,
                    // not by the kind of a subject id: this table is reached
                    // through `CreateRecord.facet`, whose keys are chosen by a
                    // sibling's *value* rather than by any id's prefix.
                    home: None,
                    ty: match field.shape {
                        FieldShape::Text | FieldShape::Date => WireType::Text,
                        FieldShape::List => WireType::Seq(&WireType::Text),
                        // The row already holds the enum's own `KNOWN` set;
                        // it reaches the contract unretyped.
                        FieldShape::Closed(tokens) => WireType::Token(TokenSource::Fixed(tokens)),
                    },
                    // Every facet field is omissible: `plan_facet_edits` maps
                    // over the edits the caller supplied and compels none.
                    presence: Presence::Optional,
                })
                .collect(),
        })
        .collect();

    ExternContracts {
        knowledge_record: SelectorTable {
            source: ExternRegion::KnowledgeRecord.label(),
            rows,
            // An unrecognised facet key is `FacetEditRefusal::UnknownField`
            // before an id is reserved — refused, not stored, not dropped.
            unknown_keys: UnknownKeys::Refused,
        },
    }
}

fn plan_checkpoints(
    root: &Path,
    prior: &DesignSnapshot,
    request: &ApplyRequest,
) -> Result<Vec<MintPlan>> {
    let mut plans = Vec::new();
    for declaration in request
        .declare
        .iter()
        .chain(accepted_declarations(prior, request))
    {
        if declaration.subject().kind() != IdKind::Checkpoint {
            continue;
        }
        // A checkpoint declaring no disposition is skipped rather than refused
        // here: the pure core owns that refusal
        // ([`Refusal::CheckpointDispositionMissing`]) and a second one here
        // would be a second implementation of it. Planning only resolves the
        // declarations that ask for an authored effect.
        let Some(dispose) = declaration.dispose() else {
            continue;
        };
        let (effect, acceptance) = match dispose {
            Dispose::Create(create) => {
                let kind = crate::knowledge::RecordKind::from_str(&create.kind, true)
                    .map_err(|known| anyhow::anyhow!("{known}"))
                    .with_context(|| {
                        format!(
                            "checkpoint {} asks to create a `{}` record",
                            declaration.subject(),
                            create.kind
                        )
                    })?;
                let title = crate::input::resolve_title(Some(create.title.clone()))?;
                let slug = crate::input::resolve_slug(&title, create.slug.clone())?;
                // D5: the declared facet is validated HERE, by the same function
                // the CLI runs, and by nothing else (`EX-3`). Siting it in this
                // walk is what makes "before any id is reserved" (`EX-2`) a
                // property of existing structure rather than a new guard —
                // `plan_checkpoints` runs before `execute_mint`, so a refusal
                // leaves no hollow record and burns no id.
                let facet = crate::knowledge::plan_facet_edits(kind, &raw_facet(create))
                    .map_err(|refused| anyhow::anyhow!("{refused}"))
                    .with_context(|| {
                        format!(
                            "checkpoint {} declares a facet on the `{}` record it creates",
                            declaration.subject(),
                            create.kind
                        )
                    })?;
                (
                    MintEffect::Create(MintKind::Knowledge {
                        kind,
                        title,
                        slug,
                        body: create.body.clone(),
                        facet,
                    }),
                    create.acceptance.as_ref(),
                )
            }
            Dispose::Adopt { record } => {
                // EX-4: kind and usable status, checked against the real record.
                crate::knowledge::adoptable(root, record)?;
                (
                    MintEffect::Adopt {
                        record: record.clone(),
                    },
                    None,
                )
            }
            Dispose::Unresolved { .. } | Dispose::NonDurable { .. } => continue,
        };
        // The mint's payload, digested ONCE and used twice (SL-249 D8). This is
        // the term `acceptance_digest` has always bound; it is now also what the
        // recovery intent journals, so "the payload changed" and "the acceptance
        // no longer describes this content" are one comparison rather than two
        // that can disagree. A second digest domain beside this one is the defect
        // the reuse exists to avoid — there is one expression, and it is here.
        //
        // Computed unconditionally rather than only when an acceptance rides.
        // Refuse rather than default: a discarded serialisation error would
        // digest the EMPTY STRING, so every declaration that failed to serialise
        // would attest identically and silently.
        let payload = crate::git::sha256(serde_json::to_string(declaration)?.as_bytes());
        let acceptance = acceptance.map(|declared| {
            let node = declaration.disposes().map_or("", DesignId::as_str);
            AcceptanceAttestation::bind(
                declared.basis.clone(),
                declared.turn.clone(),
                Fingerprint::new(acceptance_digest(
                    &payload,
                    dispose.form().as_str(),
                    node,
                    prior.run.revision,
                )),
            )
        });
        plans.push(MintPlan {
            subject: IntentSubject::Checkpoint(declaration.subject().clone()),
            effect,
            acceptance,
            // The whole `Declaration`'s serde form, so a key added to the wire
            // joins the binding automatically rather than by an enumeration
            // somebody must keep current.
            payload_digest: Some(Fingerprint::new(payload)),
        });
    }
    Ok(plans)
}

/// Run DEC-086 steps 1–5 for one mint, resuming the first incomplete effect, and
/// return the canonical id it names.
///
/// Every step is guarded by the journalled state, so a retry of the same
/// submission repeats nothing: from [`IntentState::Reserved`] onward the resumed
/// work runs against the id the journal names, **never against a fresh one**.
/// Nothing here removes or rewrites an authored record to repair a runtime
/// failure (DEC-083) — a step that cannot be resumed is reported, and the run
/// does not advance.
///
/// The six steps are the mint's, not the checkpoint's: a review pass runs the
/// same protocol against `review`'s semantics, which is the whole of D4's
/// widening (`CheckpointStep`'s tokens are unchanged — they name the steps).
/// Fold each mint's `(plan, record)` pair into the [`Resolution`] a validation
/// pass is run against.
///
/// The ONE expression both passes are built through (`DEC-250`, SL-259
/// PHASE-06). Pass 2 can refuse where pass 1 did not only through a predicate
/// that reads a resolution value, and `Refusal::CheckpointRecordUnresolved` is
/// one: it fires on a checkpoint the map does not hold. Two separate walks that
/// merely *agreed* left that identity one edit away from breaking, silently.
/// One walk makes the key set the same key set by construction.
///
/// The values still differ by pass — provisional stand-ins before the mints,
/// claimed ids after — which is what `D2` intends and what the bound at
/// `run.rs`'s `declare_checkpoint` reads — bounded by construction, see
/// [`widest_canonical_id`].
fn resolution_of<'a>(minted: impl IntoIterator<Item = (&'a MintPlan, String)>) -> Resolution {
    let mut resolution = Resolution::default();
    for (plan, record) in minted {
        match plan.checkpoint() {
            Some(checkpoint) => {
                resolution.checkpoints.insert(checkpoint.clone(), record);
            }
            None => resolution.review_pass = Some(ReviewRef::new(record)),
        }
    }
    resolution
}

/// `DEC-250` — the SL-249 `D8` retry guard, hoisted out of [`execute_mint`]'s
/// step 1 and asked of the WHOLE batch before any mint executes.
///
/// A held intent journalled a payload; this retry rebuilt one. If they disagree,
/// the acceptance journalled with the intent is bound to content this submission
/// is no longer writing, and resuming would apply it to different content. Refuse
/// — rather than repair anything afterwards (DEC-083).
///
/// **Why it is here and not at step 1.** Both of its inputs — the journal and the
/// plan's payload digest — exist before the loop, so nothing about the question
/// needs a mint to have happened. Asked per plan inside the loop, it refused a
/// batch's SECOND plan only after the FIRST plan's record had been materialised:
/// an authored write on a submission that was always going to be refused.
/// `SPEC-029` tolerates that — its guarantee is that *the run does not advance*,
/// not that nothing was written — but `DEC-250` declines to spend it when the
/// check is free to hoist.
///
/// This is the sole expression of "may this retry resume". [`execute_mint`] still
/// reads the intent, because it needs the state to route steps 2–5; it does not
/// re-ask this question.
fn refuse_unresumable_mints(
    root: &Path,
    slice: u32,
    submission: &str,
    plans: &[&MintPlan],
) -> Result<()> {
    for plan in plans {
        let Some(held) = journalled_intent(root, slice, submission, &plan.subject)? else {
            continue;
        };
        if !held.resumable_under(plan.payload_digest.as_ref()) {
            anyhow::bail!(
                "submission `{submission}` is mid-mint at `{}` and its payload has \
                 changed; re-send the payload it was journalled with, or use a new \
                 submission id",
                held.reserved_record().unwrap_or(&plan.provisional_record())
            );
        }
    }
    Ok(())
}

fn execute_mint(
    root: &Path,
    slice: u32,
    submission: &str,
    plan: &MintPlan,
    fault: FaultHook<'_>,
) -> Result<String> {
    // Step 1 — the intent, before anything else exists. This read asks only what
    // STATE the intent is in, so steps 2–5 resume at the right one; whether the
    // retry may resume AT ALL was settled for the whole batch by
    // [`refuse_unresumable_mints`] before any mint ran (DEC-250).
    let held = journalled_intent(root, slice, submission, &plan.subject)?;
    let mut intent = if let Some(held) = held {
        held
    } else {
        fault(CheckpointStep::IntentJournal);
        let fresh = RecoveryIntent::journalled(submission, plan.subject.clone())
            .accepted(plan.acceptance.clone())
            .with_payload(plan.payload_digest.clone());
        journal_intent(root, slice, &fresh)?;
        fresh
    };

    match &plan.effect {
        // An adoption needs no reservation: the id exists, so step 3 records it
        // directly and step 4 has nothing to materialise.
        MintEffect::Adopt { record } => {
            if intent.state() < IntentState::Materialised {
                fault(CheckpointStep::IdJournal);
                intent = intent.reserving(record).reaching(IntentState::Materialised);
                journal_intent(root, slice, &intent)?;
            }
        }
        MintEffect::Create(kind) => {
            if intent.state() < IntentState::Reserved {
                // Steps 2–4, with step 3 riding the id-claim midpoint.
                fault(CheckpointStep::IdClaim);
                let base = intent.clone();
                let midpoint = |_id: u32, canonical: &str| {
                    fault(CheckpointStep::IdJournal);
                    journal_intent(
                        root,
                        slice,
                        &base
                            .clone()
                            .reserving(canonical)
                            .reaching(IntentState::Reserved),
                    )?;
                    fault(CheckpointStep::RecordMaterialise);
                    Ok(())
                };
                match kind {
                    MintKind::Knowledge {
                        kind, title, slug, ..
                    } => {
                        crate::knowledge::create_record(root, *kind, title, slug, midpoint)?;
                    }
                    MintKind::Review(args) => {
                        crate::review::mint_review(root, args, midpoint)?;
                    }
                }
                // Re-read rather than reconstruct: the id this run continues
                // against is the one the JOURNAL holds, which is the same fact
                // recovery would read.
                intent = journalled_intent(root, slice, submission, &plan.subject)?
                    .context("the claimed canonical id was journalled but cannot be read back")?
                    .reaching(IntentState::Materialised);
                journal_intent(root, slice, &intent)?;
            } else if intent.state() < IntentState::Materialised {
                // Resume: the id is journalled, the bytes are not. Step 4 runs
                // against the EXACT reserved id.
                let reserved = intent
                    .reserved_record()
                    .context("a reserved mint intent with no canonical id")?
                    .to_owned();
                fault(CheckpointStep::RecordMaterialise);
                match kind {
                    MintKind::Knowledge { title, slug, .. } => {
                        let (held_kind, id) = crate::knowledge::resolve_ref(&reserved)?;
                        crate::knowledge::materialise_record_at(root, held_kind, id, title, slug)?;
                    }
                    MintKind::Review(args) => {
                        crate::review::materialise_review_at(root, &reserved, args)?;
                    }
                }
                intent = intent.reaching(IntentState::Materialised);
                journal_intent(root, slice, &intent)?;
            }
        }
    }

    let record = intent
        .reserved_record()
        .context("a materialised mint intent with no canonical id")?
        .to_owned();

    // Step 5 — status and the legal relation edges, for the kinds that have them.
    if intent.state() < IntentState::Applied {
        fault(CheckpointStep::EffectsApply);
        if match &plan.effect {
            MintEffect::Create(kind) => kind.has_record_effects(),
            MintEffect::Adopt { .. } => true,
        } {
            apply_record_effects(
                root,
                slice,
                &record,
                intent.acceptance(),
                plan.record_body(),
                plan.record_facet(),
            )?;
        }
        intent = intent.reaching(IntentState::Applied);
        journal_intent(root, slice, &intent)?;
    }
    Ok(record)
}

/// DEC-086 step 5: the record's requested status, its legal relation edges, and
/// — when the payload supplied them (SL-249) — its `.md` prose and its `[facet]`.
///
/// All of them are idempotent, which is what lets a resumed step 5 simply run
/// again: `set_authored_status` writes only on a change, `append_edge` returns
/// `Noop` when the edge is already there, the prose tier is written through
/// `entity::write_body` under `BodyMode::Replace`, and `apply_facet_edits` rides
/// `facet_write`'s `edit_in_place` (read → parse → mutate → write-once-if-changed),
/// which SETS each key rather than appending to it. A re-applied payload
/// therefore overwrites with the same bytes rather than accumulating, so "apply
/// again on resume" needs no absence check of its own (`EX-4`).
///
/// The facet arrives ALREADY VALIDATED, planned once at admission (`D-B`); there
/// is deliberately no second `plan_facet_edits` here.
fn apply_record_effects(
    root: &Path,
    slice: u32,
    record: &str,
    acceptance: Option<&AcceptanceAttestation>,
    body: Option<&str>,
    facet: &[crate::knowledge::FacetEdit],
) -> Result<()> {
    let (kind, id) = crate::knowledge::resolve_ref(record)?;
    if !facet.is_empty() {
        // Skipped entirely on an empty slice, and not merely no-op'd: the writer's
        // posture is `KeyPosture::RequirePresent` (`I6`, DEC-170), so a `concept`
        // record — whose `[facet]` is empty by design (DEC-173) — must never reach
        // it at all.
        crate::knowledge::apply_facet_edits(
            &crate::knowledge::record_toml_path(root, kind, id),
            record,
            facet,
        )?;
    }
    if let Some(text) = body {
        // Always `BodyMode::Replace` here (SL-249 PHASE-08 D3): a resumed step 5
        // re-applies the same payload and must produce the same bytes, which
        // `Append` would double.
        crate::knowledge::write_record_body(
            root,
            kind,
            id,
            text,
            crate::entity::BodyMode::Replace,
        )?;
    }
    // EX-6/DEC-088: only a user-acceptance attestation moves a created record off
    // its kind's seeded default. A payload cannot ask for `accepted`; there is no
    // field for it, and this is the only route to the state.
    if acceptance.is_some()
        && let Some(state) = crate::knowledge::accepted_status(kind)
    {
        crate::knowledge::set_record_status(root, kind, id, state)?;
    }
    let target = crate::listing::canonical_id(crate::kinds::SL, slice);
    let outcome = crate::relation::append_edge(
        &crate::knowledge::record_toml_path(root, kind, id),
        crate::relation::RelationLabel::Shapes,
        None,
        None,
        None,
        &target,
    )?;
    debug_assert!(
        matches!(
            outcome,
            crate::relation::AppendOutcome::Wrote | crate::relation::AppendOutcome::Noop
        ),
        "append_edge is total over its outcome vocabulary"
    );
    Ok(())
}

// `bind_resolved` lived here. It walked `request.declare`, where an accepted
// proposal's declarations never appear, so it could not reach them however it
// was called (`EX-3`). The binding now happens in `design_run::run::apply`, at
// the point the two origins become one batch — see D1 there.

// ── start ─────────────────────────────────────────────────────────────────

fn run_start(args: StartArgs) -> Result<()> {
    let root = resolve_root(args.path)?;
    let slice = slice_id(&args.slice)?;
    start(&root, slice, args.from_design, &|| {})
}

/// Create the run. One active run per slice in v1, so an existing snapshot is a
/// refusal rather than a silent replacement.
fn start(root: &Path, slice: u32, from_design: bool, pre_write: PreWriteHook<'_>) -> Result<()> {
    let delivery = map_delivery(root)?;
    let path = crate::state::design_snapshot_path(root, slice);
    if path.exists() {
        anyhow::bail!(
            "slice {slice:03} already has a design run at {} — v1 holds one active run \
             per slice; use `doctrine design show --format prompt` to read it",
            path.display()
        );
    }
    // Read the bytes ONCE. Import fingerprints and decomposes the same string,
    // so a second read could see a different document than the watermark
    // certifies — the divergence DEC-092 exists to make impossible.
    let AuthoredRead {
        text: document,
        fingerprint: observed,
    } = read_authored(root, slice)?;
    if observed.is_some() && !from_design {
        anyhow::bail!(
            "slice {slice:03} already has a {DESIGN_DOC} — start the run with \
             `--from-design` to adopt it as the run's baseline, which records its \
             fingerprint as the authored watermark"
        );
    }
    let uid = [RUN_UID_PREFIX, &uuid::Uuid::now_v7().to_string()].concat();
    let mut run = DesignSnapshot::new(uid.clone(), slice, observed.clone());
    run.authored.materialised = observed.is_some();
    let empty = run.clone();

    // The import itself. It is refusable, and it is refused here — before
    // `pre_write`, so a document import cannot read leaves no run behind at all.
    let imported = match document.as_deref().filter(|_| from_design) {
        Some(text) => import_authored(root, slice, &mut run, text)?,
        None => 0,
    };

    pre_write();
    recheck_watermark_before_write(root, slice, &PreWriteBasis::Watermark(observed))?;
    write_snapshot(root, slice, &run)?;
    let mut lines = vec![
        format!(
            "run {uid} revision {} stage {}",
            run.run.revision,
            run.run.stage.as_str()
        ),
        format!(
            "snapshot {}",
            crate::state::design_snapshot_path(root, slice).display()
        ),
    ];
    if from_design {
        // The honest label, on EVERY import (`EX-6`, DEC-057). Import IS the
        // runtime-loss path (design §5.5), and it cannot tell a first adoption
        // from a reconstruction after loss — nothing observable distinguishes
        // them once the snapshot is gone. So it does not guess: what it says is
        // true of both, and it says the weakness out loud rather than letting a
        // caller read a fresh uid as a resumed run.
        lines.push(format!(
            "reconstructed {imported} section(s) from {DESIGN_DOC} as unreviewed prose — \
             a NEW run, weaker than exact resume: no attestation, receipt or gate \
             clearance is inferred from authored prose"
        ));
    }
    lines.extend(design_run::relay(delivery, &empty, &run, &slice_ref(slice)));
    emit(&lines)
}

/// Seat every region of a legacy `design.md` into a fresh run, returning how
/// many were seated (`EX-2`).
///
/// The shell's whole contribution is the digests and the linked knowledge —
/// [`design_run::legacy`] owns the decomposition and [`design_run::run::import`]
/// owns the seating, so this seam surfaces a refusal rather than deciding
/// anything, exactly as [`authored_sections`] does for the adoption path.
fn import_authored(root: &Path, slice: u32, run: &mut DesignSnapshot, text: &str) -> Result<usize> {
    let regions: Vec<(design_run::legacy::Region<'_>, Fingerprint)> =
        design_run::legacy::read(text)
            .map_err(|refused| refusal(&refused))?
            .into_iter()
            .map(|region| {
                let fingerprint = authored_fingerprint(region.body);
                (region, fingerprint)
            })
            .collect();
    let entry_digests = entry_digests(&regions);
    Ok(design_run::run::import(
        run,
        &regions,
        &shaping_questions(root, slice),
        &entry_digests,
    )
    .map_err(|refused| refusal(&refused))?
    .len())
}

/// The digest of every conventional `OQ-*` entry's **headline**, keyed by the
/// document line the entry stands on — the shell's job, because the pure core
/// never hashes (`design_run` is a leaf of crate out-degree zero).
///
/// This is [`section_digests`]'s idiom one level down, and it is *additive*: no
/// existing derivation is merged into it (PHASE-15 `EX-12`).
///
/// **Extent (DEC-085 via PHASE-15 D8): the headline alone** — the exact bytes
/// the node stores as its question. Not the continuation lines, which import
/// deliberately leaves in the section body, so hashing them would invalidate a
/// node's provenance when the content it represents had not changed. Not the
/// entry text past the label either: the supported bold form carries same-line
/// prose after the headline.
///
/// Keyed by line rather than by `(section, line)`: section ids are minted by
/// [`design_run::run::import`] from region position, and duplicating that rule
/// here to build a compound key would be two implementations of one identity.
/// A line is document-global and unique, which is all the key needs to be.
///
/// Derived over EVERY region rather than only the Open Questions ones, so the
/// map is a superset of what the core will look up and its totality is a
/// property of both sides calling the same parse on the same regions — not of
/// this function reproducing the core's section-title test.
fn entry_digests(
    regions: &[(design_run::legacy::Region<'_>, Fingerprint)],
) -> std::collections::BTreeMap<usize, Fingerprint> {
    regions
        .iter()
        .flat_map(|(region, _)| design_run::legacy::open_questions(region))
        .map(|entry| {
            (
                entry.line,
                Fingerprint::new(crate::git::sha256(entry.question.as_bytes())),
            )
        })
        .collect()
}

/// The slice's **direct non-terminal shaping QUEs** — the linked knowledge
/// import seeds durable inquiry nodes from (`EX-3`, DEC-085).
///
/// Direct: one hop, the `shapes` edge the record itself authored (ADR-004 stores
/// outbound only, so this reads the source side and never a derived reciprocal).
/// Non-terminal: a settled question is not an open line of inquiry, and seeding
/// it would hand the run work somebody already finished.
///
/// A corpus that cannot be scanned yields **no** shaping questions rather than a
/// failed import: a legacy `design.md` in a tree with no knowledge records is
/// precisely the case import exists for, and refusing it would make the linked
/// half of DEC-085 a precondition of the authored half.
fn shaping_questions(root: &Path, slice: u32) -> Vec<design_run::run::ShapingQuestion> {
    let target = slice_ref(slice);
    let Ok(scanned) = crate::catalog::scan::scan_entities(
        root,
        &mut Vec::new(),
        crate::catalog::scan::ScanMode::default(),
    ) else {
        return Vec::new();
    };
    scanned
        .into_iter()
        .filter(|entity| entity.kind.prefix == crate::kinds::QUESTION_KIND.prefix)
        .filter(|entity| {
            !entity
                .status
                .as_deref()
                .is_some_and(|status| crate::knowledge::RecordKind::Question.is_terminal(status))
        })
        .filter(|entity| {
            crate::relation::targets_for(&entity.outbound, crate::relation::RelationLabel::Shapes)
                .iter()
                .any(|shaped| shaped == &target)
        })
        .map(|entity| design_run::run::ShapingQuestion {
            record: entity.key.canonical(),
            question: entity.title,
        })
        .collect()
}

// ── apply ─────────────────────────────────────────────────────────────────

fn run_apply(args: ApplyArgs) -> Result<()> {
    let root = resolve_root(args.path)?;
    let slice = slice_id(&args.slice)?;
    let payload = read_payload(&args.input)?;
    let fault = injected_fault();
    apply(&root, slice, &payload, &|| {}, &fault)
}

/// Resolve the payload from `--input`: stdin, a literal JSON object, or a file.
fn read_payload(input: &str) -> Result<String> {
    if input == STDIN_SENTINEL {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
            .context("read payload from stdin")?;
        return Ok(text);
    }
    if input.trim_start().starts_with('{') {
        return Ok(input.to_owned());
    }
    std::fs::read_to_string(input).with_context(|| format!("read payload from {input}"))
}

/// The wire shell: one `design apply` payload, parsed and run through
/// [`apply_pipeline`] under the crossing it declares.
///
/// The snapshot is read before the payload is parsed, so a slice with no run is
/// refused as such whatever the payload says.
fn apply(
    root: &Path,
    slice: u32,
    payload: &str,
    pre_write: PreWriteHook<'_>,
    fault: FaultHook<'_>,
) -> Result<()> {
    let delivery = map_delivery(root)?;
    let prior = read_snapshot(root, slice)?;
    let request = parse_payload(payload)?;
    let digest = crate::git::sha256(payload.as_bytes());
    // Every wire submission is ordinary since `SL-261` `PHASE-05`: the only
    // re-adoption is the `design adopt` verb.
    let input = PipelineInput {
        prior: &prior,
        request: &request,
        digest: &digest,
        crossing: Crossing::Ordinary,
        read: read_authored(root, slice)?,
    };
    match apply_pipeline(root, slice, input, Stop::Write, pre_write, fault)? {
        PipelineOutcome::Resumed { revision } => emit(&[format!(
            "resumed submission {} — already applied at revision {revision}; \
             the run does not advance",
            request.envelope.submission_id
        )]),
        PipelineOutcome::Candidate(applied) | PipelineOutcome::Written(applied) => emit(
            &applied_lines(&prior, &request, &applied, delivery, &slice_ref(slice)),
        ),
    }
}

/// `design adopt` — the sole lawful crossing of an authored divergence
/// (`SL-261` `sec-2`, `DEC-279`).
///
/// The order is the contract (`sec-3` *Order in `run_adopt`*): snapshot, ONE
/// read of the document, the aligned no-op, the locked refusal, then the
/// pipeline. The aligned test runs **before admission**, which is what makes a
/// document already on the watermark write nothing — not even a receipt; a retry
/// after a successful adopt lands there. The locked refusal runs before any
/// parsing, so a locked run whose document is also malformed gets the locked
/// answer rather than a marker error whose remedy is not available to it.
fn run_adopt(args: AdoptArgs) -> Result<()> {
    let root = resolve_root(args.path)?;
    let slice = slice_id(&args.slice)?;
    let fault = injected_fault();
    let prior = read_snapshot(&root, slice)?;

    // ONE read (`EX-2`/`VT-4`, RV-374 F-1): the fingerprint and the sections
    // both come from these bytes, so an edit landing between two reads cannot
    // seat one document's bodies under another's fingerprint. The pipeline's
    // pre-write re-check is the one sanctioned second observation.
    let read = read_authored(&root, slice)?;
    // The injected-editor point (`A6`): immediately after the entry read, the
    // window an in-process second read would close and a real editor does not.
    // The bytes on disk stop being the bytes the run went on to check, which the
    // pre-write re-check then catches.
    injected_authored_edit()(&design_doc_path(&root, slice))?;

    let expect = args.expect.map(Fingerprint::new);
    // Aligned: there is nothing to adopt. `--expect` absent, or naming the
    // fingerprint just read, agrees with the watermark and lands here too.
    if observe_watermark(&prior, read.fingerprint.as_ref()) == AuthoredState::Aligned
        && expect
            .as_ref()
            .is_none_or(|declared| Some(declared) == read.fingerprint.as_ref())
    {
        return emit(&[format!(
            "{DESIGN_DOC} matches the watermark {} — nothing to adopt",
            read.fingerprint
                .as_ref()
                .map_or("absent", Fingerprint::as_str)
        )]);
    }

    // Before any parse: a locked run is never adopted, whatever else the
    // document is wrong about (`EX-3`).
    design_run::run::refuse_adoption_at(prior.run.stage).map_err(|refused| refusal(&refused))?;

    let request = ApplyRequest::bare(SubmissionEnvelope {
        run_uid: prior.run.uid.clone(),
        known_revision: prior.run.revision,
        submission_id: format!("adopt-{}", uuid::Uuid::now_v7()),
    });
    // The receipt's digest is the request's OWN serialisation (`A3`), so a
    // receipt keeps one shape whichever crossing wrote it.
    let digest = crate::git::sha256(
        serde_json::to_string(&request)
            .context("serialise the adopt request")?
            .as_bytes(),
    );
    // Read off the entry read, not the snapshot: on `--dry-run` nothing is
    // re-baselined, and this is the value `--expect` takes either way.
    let adopted = read.fingerprint.clone();
    let head = read
        .text
        .as_deref()
        .and_then(design_run::document::dropped_head);
    let input = PipelineInput {
        prior: &prior,
        request: &request,
        digest: &digest,
        crossing: Crossing::Adopt { expect },
        read,
    };
    let stop = if args.dry_run {
        Stop::AfterCandidate
    } else {
        Stop::Write
    };
    match apply_pipeline(&root, slice, input, stop, &|| {}, &fault)? {
        // Unreachable by construction — a fresh `adopt-<uuidv7>` id cannot
        // already be a receipt. Handled rather than panicked because it is the
        // pure layer's answer, and a crash where a line of prose is owed is not
        // an improvement on prose.
        PipelineOutcome::Resumed { revision } => emit(&[format!(
            "submission {} was already applied at revision {revision}; the run does not advance",
            request.envelope.submission_id
        )]),
        PipelineOutcome::Candidate(applied) | PipelineOutcome::Written(applied) => {
            let mut lines = adoption_lines(&prior, &applied, adopted.as_ref(), head, args.dry_run);
            if args.diff {
                lines.extend(section_diff_lines(&prior, &applied.snapshot));
            }
            emit(&lines)
        }
    }
}

/// Parse one wire payload into its typed request.
///
/// The remedy rides the point of failure (SL-251 sec-6, DEC-225): serde's own
/// message verbatim — no paraphrase, no classifier — then the contract's
/// ADDRESS on an indented continuation, matching `Refusal::GateNotCleared`'s
/// form. `.context()` would hide serde's text in the error's source rather
/// than its `Display`, which is what a caller actually reads.
fn parse_payload(payload: &str) -> Result<ApplyRequest> {
    let parse_error = |error: &dyn std::fmt::Display| {
        anyhow::anyhow!("parse the apply payload as JSON: {error}\n  {PAYLOAD_CONTRACT_POINTER}")
    };
    // Parsed to a `Value` first so the contract can be read against it BEFORE
    // deserialisation (SL-259 DEC-244). Serde cannot do this itself at the two
    // levels that matter — `ApplyRequest` carries `#[serde(flatten)]`, which
    // forbids `deny_unknown_fields`, and the internally tagged enums buffer
    // their content — so a misspelt key used to be absorbed in silence
    // (ISS-333, ISS-328). The remedy rides both complaints identically: serde's
    // own words or the contract's, then the contract's ADDRESS on an indented
    // continuation.
    let document: serde_json::Value =
        serde_json::from_str(payload).map_err(|error| parse_error(&error))?;
    design_run::contract_check::refuse_unknown_keys(&document)
        .map_err(|refused| anyhow::anyhow!("{refused}\n  {PAYLOAD_CONTRACT_POINTER}"))?;
    // Deserialised from the ORIGINAL string rather than from `document`: serde
    // carries line and column only when it parses from text, so `from_value`
    // would keep serde's words and silently drop its position (RV-367 `F-2`) —
    // on a hand-authored payload that can run to hundreds of lines, and for the
    // whole class of shape faults this walk deliberately hands back to it. The
    // cost is one extra parse of a bounded payload.
    serde_json::from_str(payload).map_err(|error| parse_error(&error))
}

/// `design.md` as one read: its bytes and the fingerprint of **those** bytes.
///
/// Held together so nothing downstream can pair one read's fingerprint with
/// another read's sections (`RV-374` `F-1`): an edit landing between two reads
/// would otherwise seat the second document's bodies under the first's
/// watermark.
struct AuthoredRead {
    text: Option<String>,
    fingerprint: Option<Fingerprint>,
}

/// Read `design.md` once.
fn read_authored(root: &Path, slice: u32) -> Result<AuthoredRead> {
    let text = read_design_doc(root, slice)?;
    let fingerprint = text.as_deref().map(authored_fingerprint);
    Ok(AuthoredRead { text, fingerprint })
}

/// Where [`apply_pipeline`] returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// After pass 1: the candidate is validated and nothing is written. Taken by
    /// `design adopt --dry-run` (`SL-261` `PHASE-03`); the wire never stops here.
    AfterCandidate,
    /// Through to the snapshot.
    Write,
}

/// What [`apply_pipeline`] produced.
enum PipelineOutcome {
    /// The submission was already applied; the run does not advance.
    Resumed { revision: u64 },
    /// Pass 1's candidate, under [`Stop::AfterCandidate`]. Nothing written.
    Candidate(Applied),
    /// The stored candidate, under [`Stop::Write`].
    Written(Applied),
}

/// One typed submission, ready for the pipeline.
struct PipelineInput<'a> {
    prior: &'a DesignSnapshot,
    request: &'a ApplyRequest,
    /// The digest a receipt records.
    digest: &'a str,
    crossing: Crossing,
    /// The one read of `design.md` this invocation stands on.
    read: AuthoredRead,
}

/// Validate and apply one sparse idempotent mutation.
///
/// The ordering is the contract, and it is DEC-083/DEC-086's: admit, validate
/// the whole candidate, run each checkpoint's six steps, re-check the watermark,
/// then land the snapshot. An abandoned write therefore leaves the journal
/// behind on purpose — the guarantee is that the run does not advance.
///
/// **Why the candidate is validated twice.** A `create` disposition has no
/// canonical id until DEC-086 step 3 has claimed one, and DEC-063 says the whole
/// candidate is validated before any mutation. So the first pass validates
/// against a *provisional* id of the right shape and its result is discarded: an
/// unknown node, a cycle, a duplicate subject or an uncleared gate is refused
/// while the authored tier is still untouched. The second pass — the one whose
/// snapshot is stored — runs against the ids actually claimed. The pure core is
/// a function of its inputs, so running it twice costs a clone and buys the
/// guarantee that a refusable batch never leaves an orphaned record behind.
fn apply_pipeline(
    root: &Path,
    slice: u32,
    input: PipelineInput<'_>,
    stop: Stop,
    pre_write: PreWriteHook<'_>,
    fault: FaultHook<'_>,
) -> Result<PipelineOutcome> {
    let PipelineInput {
        prior,
        request,
        digest,
        crossing,
        read,
    } = input;

    match design_run::run::admit(prior, &request.envelope, digest)
        .map_err(|refused| refusal(&refused))?
    {
        Admission::Resumed { revision } => return Ok(PipelineOutcome::Resumed { revision }),
        Admission::Fresh => {}
    }

    let observed = read.fingerprint;
    let readopting = matches!(crossing, Crossing::Adopt { .. });
    if !readopting {
        refuse_authored_divergence(prior, observed.as_ref(), slice)?;
    }

    // The authored sections are the ADOPTION path's alone, parsed from the same
    // bytes `observed` fingerprints. Nothing else consumes them, and parsing
    // unconditionally would apply the §5.5 document checks to a run whose
    // document is not being adopted (a `--from-design` baseline that predates
    // the markers is the obvious casualty). An ABSENT document is left to the
    // pure layer too: §5.5 classifies how a document departs from the run, and
    // `AdoptionStale` — "design.md is absent" — is the accurate answer where
    // there is no document to classify.
    let authored = match read.text.filter(|_| readopting) {
        Some(text) => authored_sections(&text, &prior.sections.ids())?,
        None => std::collections::BTreeMap::new(),
    };
    // Every fact the gate reads, observed once this invocation (DEC-292). Built
    // before `DerivedInput` so the verifications below read the same runbook the
    // gate will, without a second asset read or a second digest.
    let declared_review = request
        .checkpoint_act
        .as_ref()
        .and_then(|act| act.disposition.as_ref());
    let gate = gate_facts(root, slice, prior, observed.clone(), declared_review)?;
    let verifications = verifications(root, slice, prior, request, gate.runbook.as_ref());
    let derived = DerivedInput {
        gate,
        // An `accept` contributes the delegate's stored declarations to this
        // batch, so their bodies need digesting too — the pure core never hashes,
        // and a proposed section whose digest nobody computed would be refused as
        // bodyless for a reason the caller cannot see.
        section_digests: section_digests(
            request
                .declare
                .iter()
                .chain(accepted_declarations(prior, request)),
        ),
        authored_sections: authored,
        verifications,
        // The claim digest, over the encoding the act itself owns. Computed here
        // because the pure layer never hashes, and computed unconditionally
        // whenever the payload carries a declaration, because a record with no
        // digest is refused rather than stored carrying an empty one.
        declaration_fingerprint: request.agent_declaration.as_ref().map(|declared| {
            design_run::ids::Fingerprint::new(crate::git::sha256(
                declared.act.claim_material(&declared.basis).as_bytes(),
            ))
        }),
    };

    // Everything refusable, refused while the authored tier is untouched — see
    // the module doc's ordering section for why that is now structural. Pass 1
    // stands in a provisional value for every id the mints will claim, so the
    // candidate validates against values of the real shape (D2), and the two
    // things that could make a provisional value validate where a claimed one
    // would not are closed rather than observed: `resolution_of` builds both
    // passes' key sets, and `widest_canonical_id` proves the claimed id fits the
    // one bound that reads it.
    let plans = plan_checkpoints(root, prior, request)?;
    // Built unconditionally, because whether a pass is OWED is pass 1's own
    // output and cannot be read before it runs. Pass 1 therefore validates
    // against an `RV` stand-in either way, and the plan is discarded below if the
    // run turns out not to be opening one.
    let review_plan = review_pass_plan(slice);
    let provisional = resolution_of(
        plans
            .iter()
            .chain(std::iter::once(&review_plan))
            .map(|plan| (plan, plan.provisional_record())),
    );
    let candidate =
        design_run::run::apply(prior, request, &crossing, &derived, digest, &provisional)
            .map_err(|refused| refusal(&refused))?;
    if stop == Stop::AfterCandidate {
        return Ok(PipelineOutcome::Candidate(candidate));
    }

    // D1: whether a pass is owed is read off pass 1's own candidate, whose value
    // was discarded until now. The provisional candidate is thrown away — only
    // this one bit survives it — so the mint runs on the same admission decision
    // the core just made, and a refused advance mints nothing.
    let opening_review = candidate.snapshot.run.stage == design_run::Stage::Reviewing
        && prior.run.stage != design_run::Stage::Reviewing;
    drop(candidate);

    // The batch the mints will walk, named once so the guard below and the loop
    // cannot disagree about what it contains.
    let minting: Vec<&MintPlan> = plans
        .iter()
        .chain(opening_review.then_some(&review_plan))
        .collect();

    // DEC-250 — everything refusable, refused ahead of the mints. This is the
    // last check that can be, and hoisting it is the whole of SL-259 PHASE-06.
    refuse_unresumable_mints(root, slice, &request.envelope.submission_id, &minting)?;

    // DEC-086 steps 1–5, per mint, resuming the first incomplete effect.
    let mut minted: Vec<(&MintPlan, String)> = Vec::with_capacity(minting.len());
    for plan in minting.iter().copied() {
        let record = execute_mint(root, slice, &request.envelope.submission_id, plan, fault)?;
        minted.push((plan, record));
    }
    let resolved = resolution_of(minted);

    let mut applied =
        design_run::run::apply(prior, request, &crossing, &derived, digest, &resolved)
            .map_err(|refused| refusal(&refused))?;

    // Rule 2: the watermark re-baselines only after the candidate validates in
    // full, and only on the adoption path.
    if readopting {
        rebaseline_watermark(&mut applied.snapshot, observed.clone());
    }

    // DEC-083/DEC-086: the journal is ordered BEFORE the snapshot. The effected
    // checkpoints already journalled themselves; this catches the forms that ask
    // for no authored effect.
    write_journal(root, slice, &applied.snapshot)?;

    pre_write();
    let basis = match (readopting, observed) {
        (true, Some(fingerprint)) => PreWriteBasis::AdmittedAt(fingerprint),
        (true, None) => PreWriteBasis::Watermark(None),
        (false, _) => PreWriteBasis::Watermark(prior.authored.watermark.clone()),
    };
    recheck_watermark_before_write(root, slice, &basis)?;
    // Step 6.
    fault(CheckpointStep::SnapshotPersist);
    write_snapshot(root, slice, &applied.snapshot)?;
    complete_journal(root, slice, &request.envelope.submission_id)?;

    Ok(PipelineOutcome::Written(applied))
}

/// The report a wire submission prints: the revision and stage it reached, the
/// lock disclosure when it took the lock, the delegation's assignments, its
/// change rows, then — last — the relay line when it owes one (`DEC-310`).
fn applied_lines(
    prior: &DesignSnapshot,
    request: &ApplyRequest,
    applied: &Applied,
    delivery: MapDelivery,
    slice_ref: &str,
) -> Vec<String> {
    let mut lines = vec![format!(
        "revision {} stage {}",
        applied.snapshot.run.revision,
        applied.snapshot.run.stage.as_str()
    )];
    // EX-5 / design R12: the residual risk is stated **in the surface**, at the
    // moment the claim is made, and not only in `design.md`. A lock rests on an
    // agent's attributed report that the user accepted — auditable, and not
    // authentication. Saying so where the lock is taken is the difference between
    // a disclosed limit and a buried one.
    if applied.snapshot.run.stage == Stage::Locked && prior.run.stage != Stage::Locked {
        lines.push(LOCK_ACCEPTANCE_DISCLOSURE.to_owned());
    }
    lines.extend(assignment_lines(
        &applied.snapshot,
        request.delegation.as_ref(),
    ));
    lines.extend(applied.rows.iter().map(design_run::render::render_row));
    lines.extend(design_run::relay(
        delivery,
        prior,
        &applied.snapshot,
        slice_ref,
    ));
    lines
}

/// The adopt verb's report (`SL-261` `EX-5`, `sec-2` *Report*).
///
/// One header line, then the change rows the core already emits, then the two
/// set-difference lines — unchanged, reordered — then the head disclosure.
/// (The `--diff` blocks are appended by the caller, after every one of these.)
/// Every derived piece is computed by the pure layer (the core's rows; the two
/// `design_run::snapshot` set differences; `document::dropped_head`); this only
/// formats them, so no second reading of the document is possible here.
///
/// The header carries the **full** fingerprint, because it is the value
/// `--expect` takes.
fn adoption_lines(
    prior: &DesignSnapshot,
    applied: &Applied,
    adopted: Option<&Fingerprint>,
    head: Option<(usize, DesignId)>,
    dry_run: bool,
) -> Vec<String> {
    let adopted = adopted.map_or("absent", Fingerprint::as_str);
    let mut lines = vec![if dry_run {
        format!("dry run — would adopt {adopted}; nothing written")
    } else {
        format!(
            "adopted {DESIGN_DOC} {adopted} at revision {}",
            applied.snapshot.run.revision
        )
    }];
    lines.extend(applied.rows.iter().map(design_run::render::render_row));

    let unchanged = applied.snapshot.sections.unchanged_since(&prior.sections);
    if !unchanged.is_empty() {
        lines.push(format!(
            "unchanged {}",
            unchanged
                .iter()
                .map(DesignId::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    lines.extend(
        applied
            .snapshot
            .sections
            .reordered_since(&prior.sections)
            .into_iter()
            .map(|(before, after)| format!("reordered {before} before {after}")),
    );
    if let Some((count, id)) = head {
        lines.push(format!(
            "head: {count} whitespace-only lines before {id} are not held; materialise drops \
             them"
        ));
    }
    lines
}

/// A unified diff per changed section (`SL-261` PHASE-04 `EX-2`, `sec-2`
/// *Report*).
///
/// Both sides come off snapshots the adoption already read — the held body from
/// `prior`, the adopted body from the candidate — so this cannot read the
/// document a second time even by accident. `similar` is confined to this
/// function: diffing is presentation, and the pure layer never learns the crate
/// exists.
fn section_diff_lines(prior: &DesignSnapshot, candidate: &DesignSnapshot) -> Vec<String> {
    candidate
        .sections
        .changed_since(&prior.sections)
        .into_iter()
        .flat_map(|(held, now)| {
            similar::TextDiff::from_lines(held.body.as_str(), now.body.as_str())
                .unified_diff()
                .context_radius(DIFF_CONTEXT_LINES)
                .header(
                    &format!("{} (run)", held.id),
                    &format!("{} ({DESIGN_DOC})", now.id),
                )
                .to_string()
                .lines()
                .map(str::to_owned)
                .collect::<Vec<String>>()
        })
        .collect()
}

/// The digest of every declared section body — the shell's job, because the pure
/// core never hashes.
///
/// Takes the declarations rather than the request so the one function serves both
/// the payload's own and an accepted proposal's: two callers computing digests two
/// ways is how the two sets end up disagreeing.
fn section_digests<'a>(
    declarations: impl Iterator<Item = &'a Declaration>,
) -> std::collections::BTreeMap<DesignId, Fingerprint> {
    declarations
        .filter_map(|declaration| {
            declaration.body().map(|body| {
                (
                    declaration.subject().clone(),
                    Fingerprint::new(crate::git::sha256(body.as_bytes())),
                )
            })
        })
        .collect()
}

/// The declarations an `accept` contributes, read off the **prior** snapshot.
///
/// The delegate's bytes are already stored; acceptance is the coordinator making
/// them its own. Read here only so their digests can be computed — the pure core
/// reads the same proposal out of the same snapshot, so neither side is trusting
/// the other's copy.
fn accepted_declarations<'a>(
    prior: &'a DesignSnapshot,
    request: &ApplyRequest,
) -> impl Iterator<Item = &'a Declaration> {
    let accepted = match request.delegation.as_ref() {
        Some(DelegationAct::Accept { id }) => prior.delegation.find(id.as_str()),
        _ => None,
    };
    accepted
        .and_then(Delegation::proposal)
        .map_or(&[][..], |proposal| proposal.declarations())
        .iter()
}

/// The assignment an `export` cut, as self-contained lines (`EX-1`).
///
/// Everything a fresh session needs and nothing it has to go and read: the run it
/// belongs to, the assignment's own id, the obligation **and its question text**,
/// the revision it was cut at, and the proposal-only contract. Unbudgeted, like
/// every rendering that is not the `prompt` projection — an assignment that
/// elided its own question would not be self-contained.
fn assignment_lines(run: &DesignSnapshot, act: Option<&DelegationAct>) -> Vec<String> {
    let Some(DelegationAct::Export { id, .. }) = act else {
        return Vec::new();
    };
    let Some(delegation) = run.delegation.find(id.as_str()) else {
        return Vec::new();
    };
    vec![
        format!(
            "assignment {} run {} obligation {} exported_at {}",
            delegation.id(),
            run.run.uid,
            delegation.obligation(),
            delegation.exported_at()
        ),
        format!("obligation_question {}", delegation.question()),
        ASSIGNMENT_CONTRACT.to_owned(),
    ]
}

/// A pure-core refusal, crossing into the shell's error channel. The *data* is
/// the contract; this is the one place it becomes prose.
fn refusal(refused: &design_run::refusal::Refusal) -> anyhow::Error {
    anyhow::anyhow!("{refused}")
}

// ── materialise ───────────────────────────────────────────────────────────

fn run_materialise(args: MaterialiseArgs) -> Result<()> {
    let root = resolve_root(args.path)?;
    let slice = slice_id(&args.slice)?;
    materialise(&root, slice, &|| {})
}

/// Render the run's sections into authored prose, then re-baseline.
fn materialise(root: &Path, slice: u32, pre_write: PreWriteHook<'_>) -> Result<()> {
    let foreign_edit = injected_authored_edit();
    let prior = read_snapshot(root, slice)?;
    let observed = read_authored_fingerprint(root, slice)?;
    refuse_authored_divergence(&prior, observed.as_ref(), slice)?;

    let body = render_document(&prior);
    let path = design_doc_path(root, slice);

    pre_write();
    recheck_watermark_before_write(
        root,
        slice,
        &PreWriteBasis::Watermark(prior.authored.watermark.clone()),
    )?;

    // `write_body` is the product's prose-write primitive and takes `dir` + `file`
    // rather than a composed path, so kind layout stays here — including creating
    // the directory, which it does not do. `Replace` stores `text` verbatim, so
    // byte-exactness survives the seam. It also skips the write when the bytes are
    // byte-identical; the revision, the watermark and the change-log floor below
    // are unconditional either way, so a no-op materialise is still a lawful
    // revision that produces no material rows.
    let dir = path
        .parent()
        .with_context(|| format!("{} has no parent directory", path.display()))?;
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    crate::entity::write_body(dir, DESIGN_DOC, &body, crate::entity::BodyMode::Replace)?;
    foreign_edit(&path)?;

    // DEC-100: re-baseline only to bytes demonstrably on disk, tolerating the
    // check-to-rename lost-update window. (DEC-105 is the superseded record —
    // its writer-lock-plus-CAS mechanism is NOT what landed.)
    //
    // The watermark below is a claim about `design.md`, so it is derived from what
    // `design.md` now *reads* rather than from what this process rendered. Deriving
    // it from `body` made the claim unfalsifiable: any write landing after the
    // re-check above was certified as Doctrine's own, and rule 1 at the next entry
    // then saw an aligned document, so the divergence became permanently invisible.
    //
    // This is NOT detection of an overwritten edit, and must not be described as
    // one. A write landing between the re-check and the rename is destroyed by the
    // rename; the bytes below then match and the run advances. That lost-update
    // window is consciously tolerated for v0.0.1 (SPEC-029). What this closes is
    // narrower and worth having on its own: Doctrine never certifies bytes it did
    // not write.
    let rendered = authored_fingerprint(&body);
    let settled = read_authored_fingerprint(root, slice)?;
    if settled.as_ref() != Some(&rendered) {
        anyhow::bail!(
            "{DESIGN_DOC} was written, then changed again before Doctrine could \
             confirm it — Doctrine wrote `{}` and now reads `{}`. The snapshot was \
             NOT advanced: its watermark still describes the previous revision, so \
             nothing has certified prose this run did not write. The document now \
             holds the other writer's bytes; re-run `design materialise` once it is \
             settled, or adopt it with `doctrine design adopt {}`.",
            rendered.as_str(),
            settled.as_ref().map_or("absent", Fingerprint::as_str),
            slice_ref(slice),
        );
    }

    let mut candidate = prior;
    candidate.run.revision = candidate.run.revision.saturating_add(1);
    candidate.authored.materialised = true;
    rebaseline_watermark(&mut candidate, Some(rendered));
    // A materialisation is a revision that produces no material rows — which is
    // exactly why the change-log floor is recorded rather than inferred from the
    // oldest surviving row.
    candidate
        .change_log
        .record(candidate.run.revision, Vec::new());
    write_snapshot(root, slice, &candidate)?;
    emit(&[format!(
        "materialised {} at revision {}",
        path.display(),
        candidate.run.revision
    )])
}

/// The authored document: one marker-addressed block per section, in **document
/// order** (`seq`) — which is not the id order `SectionGroup` keeps for
/// serialisation determinism.
///
/// The framing itself belongs to [`design_run::document::render`], with the
/// parse that inverts it. This function's whole job is choosing the order.
fn render_document(run: &DesignSnapshot) -> String {
    design_run::document::render(
        run.sections
            .document_order()
            .into_iter()
            .map(|section| (&section.id, section.body.as_str())),
    )
}

// ── show ──────────────────────────────────────────────────────────────────

/// The baseline a read projects against: the caller's declared revision, or the
/// immediately previous one.
fn baseline(run: &DesignSnapshot, declared: Option<u64>) -> u64 {
    declared.unwrap_or_else(|| run.run.revision.saturating_sub(1))
}

/// Project one turn. The shell never applies a bound — it receives an
/// already-bounded envelope and chooses a rendering (DEC-064).
///
/// The severity summary is read *here*, on every projection, because it is a fact
/// about a ledger the run only names — never state the run stores (SL-244
/// `EX-1`). A stored count would be stale on the next `design show`, which is the
/// surface the lamp exists for.
///
/// The gate's facts are observed here too, through the one builder `apply` uses
/// (DEC-292), so the envelope's forward edge evaluates what `apply` would. A
/// read declares no review disposition: the stored act is the one judged.
///
/// Record titles are read at [`Detail::Full`] only — the one detail whose
/// envelope carries the map that cites them (`DEC-303`) — so a `Normal`
/// projection pays no corpus read. `selection` is `Some` only when the shell
/// chose the run itself ([`run_tree`] without a slice).
fn project(
    root: &Path,
    run: &DesignSnapshot,
    known: u64,
    detail: Detail,
    selection: Option<RunSelection>,
) -> Result<TurnEnvelope> {
    let slice = run.run.slice;
    let facts = gate_facts(
        root,
        slice,
        run,
        read_authored_fingerprint(root, slice)?,
        None,
    )?;
    let slice_ref = slice_ref(slice);
    let titles = match detail {
        Detail::Full => record_titles(root, run),
        Detail::Normal => BTreeMap::new(),
    };
    envelope::project(
        run,
        known,
        detail,
        outstanding_by_severity(root, run)?,
        &facts,
        &slice_ref,
        &titles,
        selection,
    )
    .map_err(|refused| refusal(&refused))
}

/// The run's own pass, counted by severity — `review`'s answer in the leaf's
/// record (SL-244 `D4`).
///
/// **A run holding no pass reads nothing at all.** That is the common case below
/// `reviewing`, and skipping the read there is what keeps the lamp from charging
/// every projection a disk read for a ledger that does not exist.
///
/// **An unreadable ledger fails loud** (the owner's 2026-08-05 ruling on `Q1`).
/// The render vocabulary is two-valued — silence, or the counts — and silence
/// means *nothing outstanding*. So where the run names a pass Doctrine cannot
/// read, this errors naming the reference rather than borrowing the spelling of
/// good news. This is the one path that diverges from the gate's, which reads the
/// same failure as refusal through `review_ledger::observe_pass`.
fn outstanding_by_severity(root: &Path, run: &DesignSnapshot) -> Result<OutstandingBySeverity> {
    let Some(pass) = run.review.pass.as_ref() else {
        return Ok(OutstandingBySeverity::default());
    };
    let facts = crate::review_ledger::read_pass_facts(root, pass.review.as_str())?;
    // Disclosure (SL-268 D15, DEC-319, RV-396 `F-9`): additive only — the
    // defects feed no predicate here (EX-4/VT-5), they are printed on the
    // caller's error channel so a defective pass is visible on every read that
    // reaches this projection (`design show`/`resume`).
    for defect in &facts.defects {
        writeln!(
            std::io::stderr(),
            "{}",
            defect.warning_line(pass.review.as_str())
        )?;
    }
    let counts = facts.outstanding;
    Ok(OutstandingBySeverity {
        blocker: counts.blocker,
        major: counts.major,
        minor: counts.minor,
        nit: counts.nit,
    })
}

fn run_show(mut args: ShowArgs, color: bool) -> Result<()> {
    refuse_off_partition(&args)?;
    let root = resolve_root(args.path.take())?;
    let slice = slice_id(&args.slice)?;
    // Wildcard-free (the house rule `contract_text` states below): a sixth
    // rendering must be a compile error here, not a silently-defaulted one. Each
    // envelope arm reads the snapshot itself (`envelope_turn`, or the tree arm's
    // own read at `Detail::Full`), which is what keeps `read_snapshot` — and its
    // refusal when there is no run — off the document path entirely.
    match args.format {
        ShowFormat::Document => show_document(&root, slice, &args),
        ShowFormat::Prompt => emit(&envelope::prompt(&envelope_turn(&root, slice, &args)?)),
        ShowFormat::Status => emit(&envelope::status(&envelope_turn(&root, slice, &args)?)),
        ShowFormat::Json => {
            emit(&[
                serde_json::to_string_pretty(&envelope_turn(&root, slice, &args)?)
                    .context("render the turn envelope as JSON")?,
            ])
        }
        ShowFormat::Tree => {
            let run = read_snapshot(&root, slice)?;
            let known = baseline(&run, args.known_revision);
            emit(&tree_lines(&root, &run, known, None, color)?)
        }
    }
}

/// `design tree [SLICE]`: with a slice, exactly `show SLICE --format tree`;
/// without one, the newest open run the state tier holds (`DEC-305`).
fn run_tree(args: TreeArgs, color: bool) -> Result<()> {
    let root = resolve_root(args.path)?;
    if let Some(reference) = args.slice {
        let run = read_snapshot(&root, slice_id(&reference)?)?;
        let known = baseline(&run, None);
        return emit(&tree_lines(&root, &run, known, None, color)?);
    }
    let scan = scan_runs(&root)?;
    let Some((run, candidates)) = select_run(scan.candidates) else {
        anyhow::bail!(no_open_run(&scan.skipped));
    };
    let known = baseline(&run, None);
    let selection = RunSelection {
        candidates,
        skipped: scan.skipped,
    };
    emit(&tree_lines(&root, &run, known, Some(selection), color)?)
}

/// The tree both entry paths render: the envelope at [`Detail::Full`], laid out
/// for this terminal.
fn tree_lines(
    root: &Path,
    run: &DesignSnapshot,
    known: u64,
    selection: Option<RunSelection>,
    color: bool,
) -> Result<Vec<String>> {
    let turn = project(root, run, known, Detail::Full, selection)?;
    let style = TreeStyle {
        width: crate::tty::stdout_terminal_width(),
        colour: color,
    };
    Ok(tree::render(&turn, style))
}

/// What `design tree` says when no run is open: which command names one, and
/// every snapshot the scan could not read — an unreadable run may be the one
/// the caller wanted (STD-003).
fn no_open_run(skipped: &[SkippedSnapshot]) -> String {
    std::iter::once(format!(
        "no open design run to show — name one: `{TREE_COMMAND} SL-NNN`"
    ))
    .chain(
        skipped
            .iter()
            .map(|snapshot| format!("skipped {}: {}", snapshot.path, snapshot.reason)),
    )
    .collect::<Vec<_>>()
    .join("\n")
}

/// One run the scan read: what [`select_run`] judges it by, and the parsed
/// snapshot it carries — so the run rendered is the run judged (`DEC-305`).
struct RunCandidate<T> {
    slice: u32,
    stage: Stage,
    /// The slice's status token, as read during the scan.
    slice_status: String,
    mtime: std::time::SystemTime,
    run: T,
}

/// Choose the run `design tree` shows with no slice: drop locked runs and runs
/// of done or abandoned slices; the newest snapshot wins, an mtime tie going to
/// the higher slice. Returns the winner's payload and how many were open.
///
/// Pure over the candidates' fields; the scan is the shell's.
fn select_run<T>(candidates: Vec<RunCandidate<T>>) -> Option<(T, usize)> {
    let open: Vec<RunCandidate<T>> = candidates
        .into_iter()
        .filter(|candidate| {
            candidate.stage != Stage::Locked
                && !crate::lifecycle::is_transition_terminal(&candidate.slice_status)
        })
        .collect();
    let count = open.len();
    open.into_iter()
        .max_by_key(|candidate| (candidate.mtime, candidate.slice))
        .map(|candidate| (candidate.run, count))
}

/// Every snapshot in the state tier, read once each.
struct RunScan {
    candidates: Vec<RunCandidate<DesignSnapshot>>,
    skipped: Vec<SkippedSnapshot>,
}

/// Read every slice's snapshot under [`crate::state::design_snapshot_root`].
///
/// A child that is not a slice's canonical state directory is not a slice's
/// state, and a slice state holding no snapshot has no run; neither is a
/// candidate. Anything else that fails — the snapshot, a snapshot naming another
/// slice, its mtime, its slice's status — is **skipped with its cause** rather
/// than dropped: a status the scan could not read cannot be claimed open. A
/// missing scan root is an empty tier.
fn scan_runs(root: &Path) -> Result<RunScan> {
    let scan_root = crate::state::design_snapshot_root(root);
    let mut scan = RunScan {
        candidates: Vec::new(),
        skipped: Vec::new(),
    };
    let entries = match std::fs::read_dir(&scan_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(scan),
        Err(error) => {
            return Err(error).with_context(|| format!("read {}", scan_root.display()));
        }
    };
    let mut slices: Vec<u32> = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", scan_root.display()))?;
        // Only the directory `design_snapshot_path` itself names is a slice's
        // state: `0233/` parses as 233 but is not where 233's run lives, and
        // counting it would count one run twice (RV-392 `F-2`).
        let path = entry.path();
        if let Some(slice) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
            .filter(|&slice| {
                crate::state::design_snapshot_path(root, slice).parent() == Some(path.as_path())
            })
        {
            slices.push(slice);
        }
    }
    slices.sort_unstable();
    for slice in slices {
        let path = crate::state::design_snapshot_path(root, slice);
        match read_candidate(root, slice, &path) {
            Ok(Some(candidate)) => scan.candidates.push(candidate),
            Ok(None) => {}
            Err(error) => scan.skipped.push(SkippedSnapshot {
                path: path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
                reason: format!("{error:#}"),
            }),
        }
    }
    Ok(scan)
}

/// One slice's candidate, or `None` when its state holds no snapshot.
fn read_candidate(
    root: &Path,
    slice: u32,
    path: &Path,
) -> Result<Option<RunCandidate<DesignSnapshot>>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let run = snapshot::parse(&text)?;
    // The status judged must be the rendered run's own slice's (RV-392 `F-1`).
    anyhow::ensure!(
        run.run.slice == slice,
        "the snapshot is filed under {} but names {}",
        slice_ref(slice),
        slice_ref(run.run.slice),
    );
    let mtime = std::fs::metadata(path)?.modified()?;
    let slice_status = crate::slice::status(root, slice)?;
    Ok(Some(RunCandidate {
        slice,
        stage: run.run.stage,
        slice_status,
        mtime,
        run,
    }))
}

/// What the shell found for each record the run's dispositions cite, keyed by
/// the record id as cited (`DEC-303`). An unreadable record is carried with its
/// cause, never blanked (STD-003).
fn record_titles(root: &Path, run: &DesignSnapshot) -> BTreeMap<String, TitleLookup> {
    run.map
        .inquiry
        .nodes()
        .filter_map(|node| node.disposition()?.record())
        .map(|record| {
            let lookup = match crate::knowledge::record_title(root, record) {
                Ok(Some(title)) => TitleLookup::Found(title),
                Ok(None) => TitleLookup::NotFound,
                Err(error) => TitleLookup::Unreadable(format!("{error:#}")),
            };
            (record.to_owned(), lookup)
        })
        .collect()
}

/// The flag partition of design §5.2 / `D7`, as four refusals (SL-246 `EX-3`).
///
/// **Stated over the RENDERING, never over the spelling.** `--json` is legal at
/// `document` whether `document` was defaulted or written out, so this consults
/// `args.format`'s *value* and never clap's `ValueSource`; and it is not clap
/// `conflicts_with`, which cannot express "conflicts with four of five values".
///
/// `--path` is absent on purpose. It selects no content and no projection and sits
/// on every `Args` struct in this codebase, so the partition does not reach it — it
/// is outside **by kind, not by omission** (`F-27`: three design rounds miscounted
/// `ShowArgs` by enumerating from prose instead of from the struct).
///
/// Sited ahead of every read, so a refused invocation costs nothing — in
/// particular `--knowledge` never pays the corpus scan it names.
fn refuse_off_partition(args: &ShowArgs) -> Result<()> {
    if matches!(args.format, ShowFormat::Document) {
        if args.full {
            anyhow::bail!(
                "--full widens the turn envelope's projection, and --format document \
                 renders the design document, which is not a projection and has nothing \
                 to widen. Use `--format prompt --full`, or drop --full."
            );
        }
        if args.known_revision.is_some() {
            anyhow::bail!(
                "--known-revision selects what the turn envelope's change projection is \
                 diffed against, and --format document renders the design document, which \
                 carries no change log. Use `--format prompt --known-revision <N>`, or \
                 drop --known-revision."
            );
        }
        return Ok(());
    }
    // The rendering's own token, taken from the `ValueEnum` derive rather than
    // hand-spelled — clap single-sources the four names from the variant names, and a
    // second list here is exactly the duplication STD-001 forbids.
    let rendering = args
        .format
        .to_possible_value()
        .map_or_else(|| "?".to_owned(), |value| value.get_name().to_owned());
    // Refused on a NON-DEFAULT LEVEL rather than on the flag being present: `skip`
    // is the default, and a defaulted value cannot be an error. Mirrors
    // `commands/inspect.rs`'s `--transitive` refusal.
    if !matches!(args.knowledge, crate::knowledge::KnowledgeLevel::Skip) {
        anyhow::bail!(
            "--knowledge {} composes the design document's inbound knowledge block, and \
             --format {rendering} renders the run's turn envelope, which has no such \
             block. Use --format document (the default), or --knowledge skip.",
            args.knowledge.as_str(),
        );
    }
    if args.json {
        anyhow::bail!(
            "--json encodes the design document, and --format {rendering} renders the \
             run's turn envelope. Use --format document (the default) for --json, or \
             --format json for the envelope as a machine surface."
        );
    }
    Ok(())
}

/// The turn envelope the three envelope renderings share: snapshot → baseline →
/// detail → projection.
///
/// Reached only from an envelope arm of [`run_show`]'s match, which is what keeps
/// [`read_snapshot`] — and its refusal when there is no run — off the document path.
fn envelope_turn(root: &Path, slice: u32, args: &ShowArgs) -> Result<TurnEnvelope> {
    let run = read_snapshot(root, slice)?;
    let known = baseline(&run, args.known_revision);
    let detail = if args.full {
        Detail::Full
    } else {
        Detail::Normal
    };
    project(root, &run, known, detail, None)
}

/// The `document` rendering: the design document, then its knowledge block
/// (SL-246 `EX-1`/`EX-2`/`EX-4`/`EX-5`, DEC-261).
///
/// Composition only — this function owns no policy about which knowledge fields
/// render or what an empty facet means. It calls `select_knowledge` /
/// `render_block` / `knowledge_value`, the same four producers
/// `commands/inspect.rs` calls, and frames the block the same way. A second
/// implementation would be the failure PHASE-04 exists to prevent.
///
/// The scan is gated on the LEVEL (a property), never on the block's output being
/// empty (a proxy): at the default `skip` a document read must not pay a ~360-record
/// corpus walk (`A-d`/`I1`).
///
/// Emitted with `write!`, not [`emit`], which appends a newline per line and would
/// break `EX-2`'s verbatim contract.
fn show_document(root: &Path, slice: u32, args: &ShowArgs) -> Result<()> {
    let canonical = slice_ref(slice);
    let document = crate::slice::design_document(root, slice)?;
    let stale = stale_run_revision(root, slice, &document)?;
    let level = args.knowledge;
    let selected = select_inbound_knowledge(root, &canonical, level)?;

    let out = if args.json {
        let mut object = serde_json::Map::new();
        object.insert("kind".to_owned(), serde_json::json!("design"));
        object.insert("slice".to_owned(), serde_json::json!(canonical));
        object.insert("document".to_owned(), serde_json::json!(document));
        if let Some(selected) = selected.as_deref() {
            // The `Option` IS the omission mechanism: at `Skip` the key is ABSENT,
            // never `null` and never `[]`.
            if let Some(knowledge) = crate::knowledge::knowledge_value(root, selected, level) {
                object.insert("knowledge".to_owned(), knowledge);
            }
        }
        if let Some(run_revision) = stale {
            // `D1`: the JSON arm carries the STRUCTURE of the same fact the text arm
            // renders as a sentence — not the sentence.
            object.insert(
                "stale_run".to_owned(),
                serde_json::json!({
                    "document_revision": serde_json::Value::Null,
                    "run_revision": run_revision,
                }),
            );
        }
        serde_json::to_string_pretty(&serde_json::Value::Object(object))
            .context("render the design document as JSON")?
    } else {
        // Assembled as a `Vec<String>` and concatenated once, not accumulated with
        // `push_str(&format!(…))` — the house string-building shape.
        let mut parts = Vec::new();
        if let Some(run_revision) = stale {
            parts.push(format!(
                "note: {DESIGN_DOC} is behind its run (revision {run_revision}); \
                 doctrine design materialise {canonical}\n"
            ));
        }
        parts.push(document);
        if let Some(selected) = selected.as_deref() {
            parts.push("\nknowledge:\n".to_owned());
            parts.push(crate::knowledge::render_block(
                root, &canonical, selected, level,
            ));
        }
        parts.concat()
    };
    write!(std::io::stdout().lock(), "{out}")?;
    Ok(())
}

/// The inbound knowledge records for a subject, or `None` at the `Skip` level.
///
/// **`None` means "not asked for", and it costs nothing to produce.** The gate is on
/// the LEVEL (a property), never on the selection turning out empty (a proxy), so at
/// the default a document read pays no corpus walk at all — `A-d`/`I1`, and the
/// difference is ~2 ms against ~245 ms on this repo's own corpus. `Some(vec![])` is a
/// genuinely empty selection and stays distinct from it, which is what lets the two
/// renderers say different things about the two states.
///
/// Same preamble as `commands/inspect.rs`: one shared scan, its degradation
/// diagnostics to stderr *before* normal output (STD-003 — a degraded read is
/// disclosed, never silently skipped), then the view. The existence gate rides
/// `inspect_from`, so a subject whose record cannot be read errors here rather than
/// yielding an empty block; propagated, because the caller asked for the block.
fn select_inbound_knowledge(
    root: &Path,
    subject: &str,
    level: crate::knowledge::KnowledgeLevel,
) -> Result<Option<Vec<crate::selection::SelectedRecord>>> {
    if matches!(level, crate::knowledge::KnowledgeLevel::Skip) {
        return Ok(None);
    }
    let mut diagnostics = Vec::new();
    let scanned = crate::relation_graph::scan_entities(
        root,
        &mut diagnostics,
        crate::catalog::scan::ScanMode::default(),
    )?;
    for diag in &diagnostics {
        writeln!(
            std::io::stderr(),
            "{}: {}",
            diag.file.display(),
            diag.message
        )?;
    }
    let view = crate::relation_graph::inspect_from(&scanned, root, subject)?;
    Ok(Some(crate::relation_graph::select_knowledge(&view)))
}

/// `OQ-1`/`EX-5`: the run revision a stale `design.md` is behind, or `None` when
/// there is nothing to be behind.
///
/// **The predicate is the engine's own** — [`design_run::gate::materialisation_stale`],
/// the same one that derives `Cause::MaterialisationStale` ("`design.md` is not the
/// document this run last materialised"). A second staleness test on this path
/// would be two derivations that can disagree (STD-001). The fingerprint side
/// hashes the bytes already in hand, never a second read: a re-read could see a
/// different document than the one being printed.
///
/// `None` in three situations, and the first is the common one. **No run at all** —
/// runtime state is per-worktree and gitignored, so a landed slice has 200 KB of
/// authored design and no snapshot. **A snapshot that will not parse** — disclosed
/// on stderr and then skipped (STD-003, `Q-2`): refusing a document read over run
/// state the reader did not ask for reproduces `A2`'s failure in a second costume,
/// and it is not hypothetical, since a long-lived run can carry an event this binary
/// cannot read. **An aligned document** — the bytes on disk are what the run last
/// materialised.
fn stale_run_revision(root: &Path, slice: u32, document: &str) -> Result<Option<u64>> {
    let path = crate::state::design_snapshot_path(root, slice);
    if !path.exists() {
        return Ok(None);
    }
    let run = match std::fs::read_to_string(&path).map_err(anyhow::Error::from) {
        Ok(text) => snapshot::parse(&text),
        Err(error) => Err(error),
    };
    let run = match run {
        Ok(run) => run,
        Err(error) => {
            writeln!(
                std::io::stderr(),
                "{}: {error} — the design document renders without its run disclosure",
                path.display()
            )?;
            return Ok(None);
        }
    };
    let fingerprint = authored_fingerprint(document);
    Ok(
        design_run::gate::materialisation_stale(&run, Some(&fingerprint))
            .then_some(run.run.revision),
    )
}

// ── contract ──────────────────────────────────────────────────────────────

/// The contract as lines, for a format. Pure — no root, no snapshot, no I/O.
///
/// Split out of [`run_contract`] so the dispatch on the format is testable
/// without a process boundary. The match is **wildcard-free**: a third format
/// would be a compile error here rather than a silently-defaulted rendering.
fn contract_text(format: ContractFormat, contracts: &ExternContracts) -> Vec<String> {
    match format {
        ContractFormat::Prompt => payload_contract::render_prompt(contracts),
        ContractFormat::Json => vec![payload_contract::render_json(contracts)],
    }
}

/// Print the payload contract.
///
/// The one design verb that resolves **no root**: the contract is a pure
/// function of the binary, so it answers in a project with no design run, and
/// outside a doctrine project entirely (`sec-6`).
fn run_contract(args: ContractArgs) -> Result<()> {
    emit(&contract_text(args.format, &extern_contracts()))
}

// ── resume ────────────────────────────────────────────────────────────────

fn run_resume(args: ResumeArgs) -> Result<()> {
    let root = resolve_root(args.path)?;
    let slice = slice_id(&args.slice)?;
    let run = read_snapshot(&root, slice)?;

    // `--run` is an explicit assumption CHECK, not addressing: absent, resume
    // still works; present and wrong, it refuses rather than resuming against a
    // run the caller did not mean.
    if let Some(declared) = args.run.as_ref()
        && declared != &run.run.uid
    {
        anyhow::bail!(
            "this slice's live design run is `{}`, not `{declared}` — the context you are \
             resuming from is stale; drop `--run` to resume the live one",
            run.run.uid
        );
    }

    let known = baseline(&run, args.known_revision);
    let turn = project(&root, &run, known, Detail::Normal, None)?;
    let mut lines = envelope::resume(&turn);
    lines.extend(fragment_lines(&run, &args.known_fragment));
    lines.extend(fragment_section(&run, &args.known_fragment)?);
    // Last: the largest optional payload rides at the tail, and the incumbent
    // sections stay byte-identical, which is the cheaper diff to audit. The
    // runbook step now rides inside the envelope's forward rows (DEC-293).
    lines.extend(contract_section(&run, &args.known_contracts)?);
    emit(&lines)
}

/// Every fact the gate reads, observed this invocation (DEC-292).
///
/// The **only** constructor of [`GateFacts`] outside tests: `apply` builds one
/// for the crossing, and every read builds one to evaluate the forward edge, so
/// the two cannot be looking at different facts. `authored_fingerprint` is
/// passed in rather than read here because `apply` already holds the document
/// bytes (`read.fingerprint`) and must not read `design.md` twice; a read passes
/// [`read_authored_fingerprint`]'s answer. `declared` is the payload's review
/// disposition on `apply` and `None` on a read.
fn gate_facts(
    root: &Path,
    slice: u32,
    run: &DesignSnapshot,
    authored_fingerprint: Option<Fingerprint>,
    declared: Option<&ReviewDisposition>,
) -> Result<design_run::run::GateFacts> {
    let observed_review = observed_review(run, declared, root)?;
    Ok(design_run::run::GateFacts {
        authored_fingerprint,
        runbook: runbook_facts(run.run.stage)?,
        observed_review,
        observed_facts: observed_facts(root, slice),
    })
}

/// The `RV` this invocation must resolve, because an act names one (SL-244
/// `sec-3`) — read off the ledger, never taken on the caller's word.
///
/// **Which `RV`.** There is at most one: acts replace by act, so a run holds one
/// live `ReviewDisposed`. The *payload's* disposition wins where the batch
/// carries one, and the stored act's answers otherwise — which is what covers
/// the case [`design_run::run::apply`] already allows, a disposition recorded
/// and a stage taken in one submission, where the incoming act is the one the
/// crossing must be judged against.
///
/// **Only a `Conducted` arm names one.** A waiver disposes of the pass without
/// reading a ledger at all, so `None` is the whole answer there rather than a
/// failure to observe.
///
/// **Absence is refusal, not satisfaction.** An unreadable `RV` yields `None`
/// too, and the pure layer treats that as refusing rather than as nothing to
/// check — which is why the two are not distinguished here.
///
/// **Disclosure (SL-268 D15, DEC-319, RV-396 `F-9`), on the admission path
/// only.** Printed when `declared.is_some()` — `apply` observing the pass it is
/// about to judge a disposition against — and NOT when a mere read (`declared
/// == None`) observes the same pass for the forward-edge envelope, so a `design
/// show`/`resume` does not print the defect twice in one invocation (R1: that
/// path already prints it once, in [`outstanding_by_severity`]). Additive only:
/// the defects feed no admission predicate.
fn observed_review(
    prior: &DesignSnapshot,
    declared: Option<&ReviewDisposition>,
    root: &Path,
) -> Result<Option<ObservedReview>> {
    let stored = prior
        .acts
        .acts
        .iter()
        .find(|act| act.act == ActKind::ReviewDisposed)
        .and_then(|act| act.disposition.as_ref())
        .map(|disposed| &disposed.disposition);
    let Some(disposition) = declared.or(stored) else {
        return Ok(None);
    };
    let reference = match disposition {
        ReviewDisposition::Conducted { review } => review,
        ReviewDisposition::Waived { .. } => return Ok(None),
    };
    let Some(facts) = crate::review_ledger::observe_pass(root, reference.as_str()) else {
        return Ok(None);
    };
    if declared.is_some() {
        for defect in &facts.defects {
            writeln!(
                std::io::stderr(),
                "{}",
                defect.warning_line(reference.as_str())
            )?;
        }
    }
    Ok(Some(ObservedReview {
        reference: reference.clone(),
        concluded: facts.concluded,
        undisposed_blockers: facts.undisposed_blockers,
        unrouted_severe: facts.unrouted_severe,
    }))
}

/// Everything canonical the run does not own, observed **this invocation**
/// (SL-244 `sec-3`).
///
/// A fact the shell could not observe is *absent* rather than empty, and the
/// pure layer reads absence as changed — the gate stays shut on a missing
/// answer rather than opening on one. So an unreadable slice record contributes
/// nothing here instead of contributing a fingerprint over no edges, which is a
/// different and observable fact (an edgeless slice).
fn observed_facts(root: &Path, slice: u32) -> design_run::gate::ObservedFacts {
    design_run::gate::ObservedFacts {
        facts: crate::slice::relation_edges(root, slice)
            .ok()
            .map(|edges| {
                (
                    ObservedFact::GovernanceEdges,
                    Fingerprint::new(crate::git::sha256(
                        governance_edge_material(&edges).as_bytes(),
                    )),
                )
            })
            .into_iter()
            .collect(),
    }
}

/// [`ObservedFact::GovernanceEdges`]'s projection and encoding (SL-244 `EX-10`).
///
/// **The projection.** The slice's outbound `governed_by` edges *and* its
/// `references` edges in role `concerns` — DEC-121's own definition of the
/// governance edge set. `ADR-004` stores relations outbound-only and derives
/// reciprocity, so both classes are readable from the slice's own record with no
/// traversal and no second source that could disagree. A `references` edge in
/// any other role is an incidental topical link and stays out; the *role filter*
/// is what stops an unrelated link expiring a confirmation the user gave
/// correctly.
///
/// **The encoding.** `kind role target`, single-space separated, `-` where an
/// edge carries no role, one per line, LF-terminated, UTF-8. Kind and role are
/// in the line because the set has two classes: without them `governed_by
/// ADR-004` and `references(concerns) ADR-004` would encode identically, so
/// swapping one for the other would not move the fingerprint and the projection
/// would be blind to exactly the change it exists to observe.
///
/// The lines are collected into a [`BTreeSet`](std::collections::BTreeSet), which
/// is *set semantics and ascending order in one type*: the fingerprint is a fact
/// about the edge **set**, so two runs that added the same edges in different
/// orders must agree, or the fact expires for no reason anybody can name.
///
/// **Why the shell owns this and not [`design_run::gate`].** `ObservedFact` says
/// the projection obligation is part of the member rather than of the call site,
/// and `AgentAct::claim_material` honours that in the leaf. This one cannot:
/// `design_run` is an ADR-001 leaf with **crate out-degree zero**, and both
/// halves of this projection are spelled in `crate::relation`'s vocabulary —
/// filtering on `RelationLabel`/`Role` from inside the leaf would mean
/// re-spelling their tokens as literals, which is the drift STD-001 forbids.
/// [`acceptance_digest`] is the in-shell precedent for a projection over state
/// the leaf cannot name.
fn governance_edge_material(edges: &[RelationEdge]) -> String {
    edges
        .iter()
        .filter(|edge| {
            matches!(
                (edge.label, edge.role),
                (RelationLabel::GovernedBy, _) | (RelationLabel::References, Some(Role::Concerns))
            )
        })
        .map(|edge| {
            format!(
                "{}{GOVERNANCE_EDGE_SEPARATOR}{}{GOVERNANCE_EDGE_SEPARATOR}{}\n",
                edge.label.name(),
                edge.role.map_or(GOVERNANCE_EDGE_NO_ROLE, Role::name),
                edge.target,
            )
        })
        .collect::<std::collections::BTreeSet<String>>()
        .into_iter()
        .collect()
}

/// The runbook guarding `stage`'s outbound edge, read and digested — the shell
/// half of `EX-18`'s split (SL-233 PHASE-16).
///
/// Doctrine hashes; the pure core compares. [`design_run::runbook::Step::material`]
/// is the canonical, version-tagged encoding and lives in the leaf; the
/// `sha256` over it is here, because a leaf may not reach the impure `git` seam
/// without losing the out-degree-zero property `tests/e2e_design_*.rs` compile
/// against.
///
/// Resolved from the **embed**, through the same path the process fragments use.
/// Per the owner's 2026-07-31 ruling (b) the project-override seam is identified
/// and deferred (IMP-372), so there is deliberately no project-path lookup here.
///
/// A stage whose outbound edge carries no runbook yields `None`, which is a real
/// answer rather than a missing case — the shape [`design_run::prompt::Fragment::for_stage`]
/// already uses for a locked run.
fn runbook_facts(stage: Stage) -> Result<Option<design_run::run::RunbookFacts>> {
    let Some(key) = forward_runbook(stage) else {
        return Ok(None);
    };
    let text = crate::install::asset_text(&key.asset_key())?;
    let book = design_run::runbook::Runbook::parse(key, &text)
        .with_context(|| format!("the shipped runbook `{}` is invalid", key.asset_key()))?;
    let digests = book
        .steps()
        .iter()
        .map(|step| {
            (
                step.id().to_owned(),
                crate::git::sha256(step.material().as_bytes()),
            )
        })
        .collect();
    Ok(Some(design_run::run::RunbookFacts { key, book, digests }))
}

/// Every `verify` this submission calls for, executed.
///
/// **Outside the admit→persist span, deliberately** (VA-2). A subprocess of
/// unbounded duration between admission and the snapshot write would widen
/// exactly the window DEC-092's pre-write recheck exists to narrow. These run
/// while nothing is held; the results enter the pure core as derived facts and
/// the core decides what they mean.
///
/// Two seams ask for a check, and one payload may carry both acts:
///
/// - **`EX-10`** — the step a `discharge` names, so a step carrying a check is
///   never recorded on the claim alone.
/// - **`EX-11`** — every already-verified step of the runbook a `stage` act
///   would cross, re-read *now*. A record certifies the world as it stood when
///   it was written; without this the run could carry a stale pass through the
///   gate, which is the adherence theatre the clause exists to beat.
///
/// A step is checked at most once per submission even when both seams want it:
/// two spawns of the same command microseconds apart answer one question.
fn verifications(
    root: &Path,
    slice: u32,
    prior: &DesignSnapshot,
    request: &ApplyRequest,
    facts: Option<&design_run::run::RunbookFacts>,
) -> Vec<design_run::runbook::StepVerification> {
    let Some(facts) = facts else {
        return Vec::new();
    };
    let mut results = Vec::new();
    if let Some(declared) = request.discharge.as_ref() {
        // A skip is a DISCLOSED deviation from doing the step at all, so there
        // is nothing to corroborate. Running the check anyway would refuse the
        // one escape hatch a step the agent cannot satisfy has (`EX-9`).
        if declared.outcome != DischargeClaim::Skipped {
            results.extend(
                facts
                    .book
                    .step(&declared.step)
                    .and_then(|step| check(root, slice, &prior.run.uid, step)),
            );
        }
    }
    let Some(stage) = request.stage.as_ref() else {
        return results;
    };
    // The edge this act would cross, and only it — the guard is evaluated per
    // edge (`EX-16`), so re-checking a runbook the move does not face would
    // block on an obligation that is not at hand.
    if design_run::gate::Advance::between(prior.run.stage, stage.to)
        .map(design_run::gate::boundary_runbook)
        != Some(facts.key)
    {
        return results;
    }
    for step in facts.book.steps() {
        // A SKIPPED step is not re-checked, for the reason a skipped discharge
        // is not checked: the deviation is disclosed and there is nothing to
        // corroborate. An undischarged one already blocks the gate on its own.
        let verified = facts
            .book
            .live_discharge(step, &prior.runbook.discharges, &facts.digests)
            .is_some_and(|held| held.outcome() == design_run::runbook::DischargeOutcome::Verified);
        if verified && !results.iter().any(|held| held.step == step.id()) {
            results.extend(check(root, slice, &prior.run.uid, step));
        }
    }
    results
}

/// Run one step's `verify`, if it carries one.
///
/// Returns `None` only when there is nothing to run. A failure to *spawn* is
/// not `None` — it is a result with no exit code, so the core fails closed on
/// it rather than treating an unrunnable check as an absent one.
fn check(
    root: &Path,
    slice: u32,
    run: &str,
    step: &design_run::runbook::Step,
) -> Option<design_run::runbook::StepVerification> {
    let argv = design_run::runbook::interpolate(
        step.verify()?,
        design_run::runbook::Bindings {
            slice: &crate::listing::canonical_id(crate::kinds::SL, slice),
            run,
            repo_root: &root.display().to_string(),
            step: step.id(),
        },
    );
    // Non-empty by validation (`EX-3` refuses an empty argv), and each element
    // goes to `exec` whole — there is no shell between them.
    let (program, args) = argv.split_first()?;
    // Spelled in full: bare `Command` in this crate is the CLI enum.
    let outcome = std::process::Command::new(program)
        .args(args)
        .current_dir(root)
        .output();
    Some(match outcome {
        Ok(out) => design_run::runbook::StepVerification {
            step: step.id().to_owned(),
            exit: out.status.code(),
            output: [
                String::from_utf8_lossy(&out.stdout).into_owned(),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ]
            .concat(),
        },
        Err(err) => design_run::runbook::StepVerification {
            step: step.id().to_owned(),
            exit: None,
            output: err.to_string(),
        },
    })
}

/// The runbook on `stage`'s single outbound forward edge.
///
/// Asking "which runbook applies where the run stands" and asking "which runbook
/// guards this edge" are the same question, because
/// [`design_run::gate::Advance::from_stage`] answers the first and the forward
/// relation is closed. `Locked` has no outbound edge, so it has no runbook.
fn forward_runbook(stage: Stage) -> Option<design_run::runbook::RunbookKey> {
    design_run::gate::Advance::from_stage(stage).map(design_run::gate::boundary_runbook)
}

/// The process fragment the run's stage obliges, bound to its bytes by digest.
///
/// The digest is a *bare* `sha256` string, not a [`Fingerprint`]: a fragment
/// receipt identifies an embedded asset, which is a different kind from the
/// authored-document watermark, and `FragmentReceipt::digest` is typed to match.
///
/// A locked run obliges nothing, so it emits nothing — `for_stage` returning
/// `None` is a real answer, not a missing case.
///
/// What a receipt elides is the BODY and only the body. The `name@digest` header
/// rides unconditionally, and so does the `TurnEnvelope` above: a caller that
/// declared a stale receipt, or lost the bytes it claimed, must still be able to
/// tell what it is missing. Omitting the identity as well would make recovery
/// depend on the caller already knowing what it failed to keep.
fn fragment_section(run: &DesignSnapshot, declared: &[String]) -> Result<Vec<String>> {
    let Some(fragment) = design_run::prompt::Fragment::for_stage(run.run.stage) else {
        return Ok(Vec::new());
    };
    let body = crate::install::asset_text(&fragment.asset_key())?;
    let digest = crate::git::sha256(body.as_bytes());

    // A receipt is current iff it names THIS fragment at THESE bytes. Anything
    // else — a stale digest, another fragment, a bare name, no receipt at all —
    // re-sends the body.
    let holds_current = declared.iter().any(|entry| {
        design_run::prompt::Fragment::parse_receipt(entry) == Some((fragment, digest.as_str()))
    });

    let mut lines = vec![format!("fragment {}", fragment.receipt(&digest))];
    if !holds_current {
        lines.push(body);
    }
    Ok(lines)
}

/// What the run says about the fragments the caller claims to hold.
///
/// Reports agreement or absence; it never *withholds* anything the projection
/// would otherwise have carried, because a flag that changes what a read means
/// is a flag a caller has to remember.
/// The stage-entry receipt's contract block — the shell half of the split
/// [`design_run::prompt::contract_block`] makes, built the same way as
/// [`fragment_section`]: Doctrine resolves and reads, the pure core renders.
///
/// Selected by [`design_run::gate::Advance::from_stage`], exactly as the runbook
/// step is. A locked run therefore emits nothing — no outbound edge, nothing to
/// guard, nothing to deliver — which is the same real answer
/// [`design_run::prompt::Fragment::for_stage`] and
/// [`design_run::gate::boundary_runbook`] already give there.
///
/// A caller that declared this edge gets every header and no narrative, and the
/// read is **skipped** rather than performed and discarded: there is nothing to
/// elide if nothing was fetched. An unknown or mismatched token elides nothing,
/// which is the fail-open-to-delivery rule the fragment register already
/// follows — the parse is closed over the edge vocabulary, so a token no edge
/// answers to can never read as a hold.
///
/// The token is bare and is NOT folded into the fragment receipt. A fragment
/// binds bytes by digest and a contract deliberately does not, so folding would
/// force one of them to change. Two tokens on one emission is the cheaper
/// answer.
fn contract_section(run: &DesignSnapshot, declared: &[String]) -> Result<Vec<String>> {
    let Some(edge) = design_run::gate::Advance::from_stage(run.run.stage) else {
        return Ok(Vec::new());
    };
    let holds_current = declared
        .iter()
        .any(|token| design_run::gate::Advance::parse(token) == Some(edge));

    let mut bodies = std::collections::BTreeMap::new();
    if !holds_current {
        for condition in design_run::gate::cumulative_conditions(edge.to()) {
            let body = crate::install::asset_text(&condition.contract_asset_key())?;
            bodies.insert(condition, body);
        }
    }
    Ok(design_run::prompt::contract_block(edge, &bodies))
}

fn fragment_lines(run: &DesignSnapshot, declared: &[String]) -> Vec<String> {
    declared
        .iter()
        .map(|name| {
            let held = run
                .fragments
                .fragments
                .iter()
                .find(|fragment| &fragment.name == name);
            match held {
                Some(fragment) => {
                    format!("known_fragment {name} held digest {}", fragment.digest)
                }
                None => format!("known_fragment {name} NOT held by this run"),
            }
        })
        .collect()
}

#[cfg(test)]
#[expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: fail-fast on internal invariant violations"
)]
mod tests {
    use super::*;

    /// The fault hook these tests inject: none. They exercise the pre-write
    /// window, not the six-step crash points, which are e2e because a crash is
    /// only observable across a process boundary.
    fn no_fault(_: CheckpointStep) {}

    /// A `select_run` candidate whose payload is its own slice number, so a test
    /// reads the winner straight off the result.
    fn candidate(slice: u32, stage: Stage, status: &str, mtime_secs: u64) -> RunCandidate<u32> {
        RunCandidate {
            slice,
            stage,
            slice_status: status.to_owned(),
            mtime: std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime_secs),
            run: slice,
        }
    }

    /// SL-266 PHASE-03 `VT-1`: locked runs and done/abandoned slices are never
    /// chosen; the newest snapshot wins; the count is of open runs only; an
    /// empty or all-closed tier chooses nothing.
    #[test]
    fn select_run_picks_the_newest_open_run() {
        let chosen = select_run(vec![
            candidate(1, Stage::Exploring, "started", 10),
            candidate(2, Stage::Drafting, "design", 20),
            candidate(3, Stage::Locked, "started", 99),
            candidate(4, Stage::Exploring, "done", 98),
            candidate(5, Stage::Exploring, "abandoned", 97),
        ]);
        assert_eq!(chosen, Some((2, 2)));
        assert_eq!(select_run::<u32>(Vec::new()), None);
        assert_eq!(
            select_run(vec![candidate(3, Stage::Locked, "started", 1)]),
            None
        );
    }

    /// SL-266 PHASE-03 `VT-1`: an mtime tie goes to the higher slice, whatever
    /// order the scan produced them in.
    #[test]
    fn select_run_breaks_mtime_ties_by_slice() {
        for order in [[7, 9], [9, 7]] {
            let chosen = select_run(
                order
                    .iter()
                    .map(|&slice| candidate(slice, Stage::Exploring, "started", 5))
                    .collect(),
            );
            assert_eq!(chosen, Some((9, 2)));
        }
    }

    /// `SL-251 PHASE-05/VA-1` — print the contract over the **real** extern
    /// table, for a human reading against `render-sample.md` §2.
    ///
    /// Sited here and not beside the renderers because this is the one tier
    /// where `design_run` and `knowledge` are both in scope: rendering the full
    /// closure needs the real `RecordKind` / `facet_fields` table, and a leaf
    /// test that reached for it would land a leaf → command edge (ADR-001).
    ///
    /// Not an assertion, and deliberately not a golden — the sample predates the
    /// generator and pinning the two together would pin the generator to a
    /// transcription. The golden is `PHASE-06`'s, against the committed file.
    #[ignore = "prints the rendered contract for SL-251 PHASE-05/VA-1; not an assertion"]
    #[test]
    fn print_the_rendered_payload_contract() {
        for line in crate::design_run::payload_contract::render_prompt(&extern_contracts()) {
            println!("{line}");
        }
    }

    // --- SL-251 PHASE-06: the pull surface and the published document ---------
    //
    // The golden below is sited here rather than beside the renderers for a
    // mechanical reason, the same one that sited pin 5's kind-set equality and
    // PHASE-05's printer here: the committed document must be `render_document`'s
    // output over the **real** extern table, and only this tier can build one —
    // `payload_contract.rs` names `crate::` nowhere (ADR-001). A leaf-sited golden
    // could only pass the two-row `extern_fixture()`, and would then pin the
    // *shipped* document to a stub, describing a knowledge region that does not
    // exist with a passing test underneath it.

    use clap::Parser as _;

    use crate::design_run::payload_contract::{
        PAYLOAD_CONTRACT_PATH, PAYLOAD_CONTRACT_SCHEMA, render_document,
    };

    /// A parser harness for the design verbs alone, so this module's private
    /// argument fields are readable from the parse result.
    #[derive(clap::Parser, Debug)]
    struct ContractCli {
        #[command(subcommand)]
        command: DesignCommand,
    }

    /// The parsed `contract` args, or a panic naming what was expected.
    fn parse_contract(args: &[&str]) -> ContractArgs {
        let parsed = ContractCli::try_parse_from(args).expect("the contract verb parses");
        let DesignCommand::Contract(args) = parsed.command else {
            panic!("the contract verb")
        };
        args
    }

    /// `EX-2` — `--format` alone, defaulting to `prompt`.
    ///
    /// The two `is_err()` rows are the half a reviewer would otherwise take on
    /// trust: the contract is a property of the binary, so there is no slice to
    /// name and no root to point at.
    #[test]
    fn contract_takes_format_alone_and_defaults_to_prompt() {
        assert_eq!(
            parse_contract(&["x", "contract"]).format,
            ContractFormat::Prompt
        );
        assert_eq!(
            parse_contract(&["x", "contract", "--format", "json"]).format,
            ContractFormat::Json
        );
        assert!(
            ContractCli::try_parse_from(["x", "contract", "SL-001"]).is_err(),
            "no positional slice"
        );
        assert!(
            ContractCli::try_parse_from(["x", "contract", "-p", "/tmp"]).is_err(),
            "no -p/--path: there is no root to resolve"
        );
    }

    /// `EX-3` — the format dispatch, over the real extern table.
    ///
    /// Both line counts are asserted, so a transposed pair of arms cannot pass by
    /// producing *some* output on each side.
    #[test]
    fn contract_text_dispatches_on_the_format() {
        let contracts = extern_contracts();

        let prompt = contract_text(ContractFormat::Prompt, &contracts);
        assert!(
            prompt.len() > 100,
            "the prompt rendering is the whole closure, not a stub ({} lines)",
            prompt.len()
        );
        assert!(
            prompt
                .first()
                .is_some_and(|line| line.starts_with("payload ApplyRequest")),
            "the root block leads: {:?}",
            prompt.first()
        );

        let json = contract_text(ContractFormat::Json, &contracts);
        assert_eq!(json.len(), 1, "the machine surface is one document");
        let document: serde_json::Value =
            serde_json::from_str(&json[0]).expect("the json arm emits a JSON document");
        assert_eq!(
            document.get("schema").and_then(serde_json::Value::as_str),
            Some(PAYLOAD_CONTRACT_SCHEMA)
        );
    }

    /// `VT-1` — the published document's golden.
    ///
    /// Read from **disk** at runtime, never through the embed. The committed file
    /// is the artefact being published; the embed is a copy of it that this same
    /// build produced, so comparing the renderer against the embed could only
    /// confirm the build agreed with itself. Whether an `install/` edit currently
    /// invalidates the embed is a build-system detail this pin deliberately does
    /// not rest on — if it ever stops holding, an embed comparison false-greens
    /// after every edit, and silently.
    #[test]
    fn the_published_payload_contract_matches_the_renderer() {
        let path = crate::test_support::repo_root().join(PAYLOAD_CONTRACT_PATH);
        let shipped = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read the shipped contract at {}: {e}", path.display()));
        assert_eq!(
            render_document(&extern_contracts()),
            shipped,
            "the shipped payload contract has drifted from the table — re-render with \
             `cargo test --bin doctrine regen_payload_contract -- --ignored`, never hand-edit ({})",
            path.display()
        );

        // The shipped surface goes to client projects (POL-002), where a
        // per-repo sequential id resolves to an unrelated record. The positive
        // control fires the detector on a known citation first, or the two
        // absence assertions below are unfalsified.
        assert!(
            crate::design_run::artifact::cites_a_repo_private_id("rendered from ISS-333"),
            "the detector fires on a known citation"
        );
        assert!(
            shipped.len() > 1000 && shipped.contains("ApplyRequest"),
            "a whole contract, not an empty or truncated file ({} bytes)",
            shipped.len()
        );
        assert!(
            !crate::design_run::artifact::cites_a_repo_private_id(&shipped),
            "the shipped contract cites no per-repo sequential id"
        );
        // A design-section annotation is lowercase and unlisted, so the detector
        // above cannot see it — and it means nothing in a client project.
        assert!(
            cites_a_design_section("as (sec-6) explains"),
            "the annotation detector fires on a known citation"
        );
        assert!(
            !cites_a_design_section(&shipped),
            "a design-section annotation shipped"
        );
    }

    /// Whether `text` carries a design-section annotation — `sec-` followed by a
    /// **digit**, e.g. `(sec-6)`.
    ///
    /// Digit-sensitive for the same reason
    /// [`crate::design_run::artifact::cites_a_repo_private_id`] is: a bare
    /// `sec-` also opens the design run's own section-**id namespace**, which the
    /// contract renders as `id(sec-)` in five places and which a client project
    /// needs in order to send a well-formed payload at all. Only the digit
    /// distinguishes a citation of *this repository's* design document from wire
    /// vocabulary.
    fn cites_a_design_section(text: &str) -> bool {
        const ANNOTATION: &str = "sec-";
        text.match_indices(ANNOTATION).any(|(at, _)| {
            text.get(at + ANNOTATION.len()..)
                .and_then(|rest| rest.chars().next())
                .is_some_and(|char| char.is_ascii_digit())
        })
    }

    /// `EX-8` — the published contract is sealed `fixed`, asserted rather than
    /// merely written.
    ///
    /// Fail-closed admission already rejects an **absent** or out-of-vocabulary
    /// `customization`, but `fixed` and `customizable` are both admissible and
    /// the manifest runs the majority the other way, so a drift to that majority
    /// is silent and the seal would otherwise have no enforcement anywhere. It is
    /// sealed because an edited copy would describe a payload the binary does not
    /// accept — the same reason the document's own banner gives.
    ///
    /// The backing is derived from [`PAYLOAD_CONTRACT_PATH`] rather than spelled
    /// again (STD-001); `install/` is enumerated flat, so a backing key is the
    /// path's file name.
    #[test]
    fn the_published_contract_is_sealed_fixed() {
        let manifest = crate::publication::PublicationManifest::admit(
            &crate::asset_source::publication_manifest_bytes_from_disk(),
        )
        .expect("shipped publication manifest admits from disk");

        let backing = Path::new(PAYLOAD_CONTRACT_PATH)
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .expect("the contract path names a file");
        assert!(
            manifest.declares_backing(backing),
            "{backing} is published by backing, not only addressed"
        );

        let entry = manifest
            .entries()
            .iter()
            .find(|entry| entry.address().as_str() == PUBLISHED_CONTRACT_ADDRESS)
            .unwrap_or_else(|| panic!("{PUBLISHED_CONTRACT_ADDRESS} is published"));
        assert_eq!(
            entry.customization(),
            crate::publication::CustomizationStatus::Fixed,
            "the published contract is sealed: an edited copy would describe a \
             payload the binary does not accept"
        );
    }

    /// The stable logical address the published contract answers to — the row
    /// this module's seal assertion selects. Deliberately distinct from both the
    /// on-disk path and the embed key (`sec-5`).
    const PUBLISHED_CONTRACT_ADDRESS: &str = "reference/design-payload-contract.md";

    /// Re-render the shipped document.
    ///
    /// A test rather than a CLI verb, and named so the golden's failure message
    /// can point at it: re-rendering is a dev act in this repository and
    /// meaningless in a client project, where the file is a read-only artefact of
    /// an installed binary.
    #[test]
    #[ignore = "writes the shipped contract; run deliberately after a table or renderer change"]
    fn regen_payload_contract_writes_the_shipped_file() {
        let path = crate::test_support::repo_root().join(PAYLOAD_CONTRACT_PATH);
        std::fs::write(&path, render_document(&extern_contracts()))
            .unwrap_or_else(|e| panic!("write the shipped contract to {}: {e}", path.display()));
    }

    /// A repo root with a slice tree and a started run. Returns the root.
    fn fixture(dir: &Path) -> u32 {
        std::fs::create_dir_all(dir.join(".doctrine")).unwrap();
        std::fs::create_dir_all(dir.join(crate::kinds::SLICE_DIR).join("001")).unwrap();
        start(dir, 1, false, &|| {}).unwrap();
        1
    }

    /// The payload envelope for a fresh submission at `revision`.
    fn envelope(root: &Path, slice: u32, revision: u64, submission: &str) -> String {
        let run = read_snapshot(root, slice).unwrap();
        format!(
            "\"run_uid\":\"{}\",\"known_revision\":{revision},\"submission_id\":\"{submission}\"",
            run.run.uid
        )
    }

    /// `SL-251 PHASE-07 VT-3` / `sec-8` pin 7's refusal bullet — the
    /// point-of-failure remedy `DEC-225` argues the slice on. A manual read
    /// (`VA-1`) leaves an audit nothing to re-derive, so this is a test as well.
    /// The successor to `SL-251`'s `VT-3`, which pinned that a misspelt key on
    /// `Declaration` came back in **serde's own words** (`DEC-225`'s
    /// point-of-failure remedy, and true when three of twelve wire types carried
    /// `deny_unknown_fields` and the rest silently dropped).
    ///
    /// `SL-259`'s walk runs before deserialisation, so it now answers this case
    /// too and a caller no longer sees serde's text for it. That is a
    /// supersession rather than a regression, and the assertions below are why:
    /// the walk names the key, the type, the path and **every** admitted key,
    /// where serde named the key and its expectations alone — and it does so
    /// identically for a type that carries the attribute and one that cannot.
    /// `sec-8` pin 1 is what makes the two safely interchangeable: the contract's
    /// key set is held equal to serde's against a fully populated value.
    ///
    /// `DEC-225` is intact. It argues against *paraphrasing* a serde error into
    /// a classifier that loses detail; this is not a wrapper over serde's error
    /// but an earlier check carrying strictly more.
    #[test]
    fn one_unknown_key_refusal_shape_covers_every_wire_type() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);
        // `Declaration` DOES carry `deny_unknown_fields` — serde would have
        // caught this one unaided.
        let attributed = format!(
            "{{{},\"declare\":[{{\"subject\":\"inq-1\",\"question\":\"q\",\"blocking\":false,\"cursror\":\"inq-1\"}}]}}",
            envelope(root, slice, 1, "sub-1")
        );
        let error = apply(root, slice, &attributed, &|| {}, &no_fault)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("cursror") && error.contains("Declaration"),
            "the refusal names the key and the type that admitted it: {error}"
        );
        assert!(
            error.contains("declare[0].cursror"),
            "and locates it, which serde's own message could not: {error}"
        );
        assert!(
            error.contains("`subject`") && error.contains("`dispose`"),
            "and names what the type DOES admit, first row to last — the half a \
             caller acts on: {error}"
        );
        assert!(
            error.contains(&format!("\n  {PAYLOAD_CONTRACT_POINTER}")),
            "carrying the remedy on an indented continuation, matching \
             Refusal::GateNotCleared's form: {error}"
        );
    }

    /// The walk's half of the same promise (`SL-259` `PHASE-03`, `EX-1`/`EX-4`):
    /// a key serde structurally cannot see is refused at the CLI, not just in
    /// the leaf's own suite. `stage` is a top-level key inside `ApplyRequest`'s
    /// flatten envelope — the one case a caller hand-authors from scratch, and
    /// the one `deny_unknown_fields` can never be applied to (`ISS-333`).
    #[test]
    fn an_unknown_key_serde_cannot_see_is_refused_at_the_cli() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);
        let payload = format!(
            "{{{},\"stagge\":{{\"to\":\"shaping\"}}}}",
            envelope(root, slice, 1, "sub-1")
        );
        let error = apply(root, slice, &payload, &|| {}, &no_fault)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("stagge") && error.contains("ApplyRequest"),
            "the refusal names the key and the type that admitted it: {error}"
        );
        assert!(
            error.contains("`stage`"),
            "and what was expected instead: {error}"
        );
        assert!(
            error.contains(&format!("\n  {PAYLOAD_CONTRACT_POINTER}")),
            "carrying the remedy on an indented continuation, like every other \
             wire-level complaint: {error}"
        );
    }

    /// VT-9 / EX-11 / §9.2 — an edit injected into the named pre-write window
    /// abandons the write. Both halves are asserted, because a test that only
    /// checks the error does not prove the write was abandoned: the snapshot
    /// file is byte-identical, and the run advanced no stage and cleared no
    /// gate.
    #[test]
    fn edit_in_prewrite_window_abandons_the_write() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);
        let snapshot_path = crate::state::design_snapshot_path(root, slice);
        let doc = design_doc_path(root, slice);

        let before = std::fs::read(&snapshot_path).unwrap();
        let payload = format!(
            "{{{},\"declare\":[{{\"subject\":\"inq-1\",\"question\":\"q\",\"blocking\":false}}]}}",
            envelope(root, slice, 1, "sub-1")
        );

        // The hook lands a hand-edit AFTER the candidate is built and BEFORE the
        // snapshot write — the exact window rule 3 must catch.
        let hook = || {
            std::fs::write(&doc, b"a human wrote this mid-invocation\n").unwrap();
        };
        let error = apply(root, slice, &payload, &hook, &no_fault).unwrap_err();
        assert!(
            error.to_string().contains("pre-write window"),
            "the pre-write re-check abandoned the write: {error}"
        );

        // The run did not advance.
        assert_eq!(
            std::fs::read(&snapshot_path).unwrap(),
            before,
            "the snapshot is byte-identical"
        );
        let after = read_snapshot(root, slice).unwrap();
        assert_eq!(after.run.revision, 1, "no revision advance");
        assert_eq!(after.run.stage, crate::design_run::Stage::Exploring);
        assert!(
            after
                .map
                .inquiry
                .get(&DesignId::parse("inq-1").unwrap())
                .is_none()
        );
        assert_eq!(after.change_log.rows.len(), 0, "no rows recorded");
    }

    /// VT-9 / §9.2 — for a checkpoint-bearing `apply` abandoned in that window,
    /// effects ordered before the snapshot under DEC-083/DEC-086 remain, are
    /// recoverable through the submission-keyed journal, and produce no
    /// duplicate on retry. The assertion is that the run did not advance, never
    /// that no byte was written.
    #[test]
    fn checkpoint_effects_survive_an_abandoned_write_without_duplicate() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);
        let doc = design_doc_path(root, slice);

        // A node to dispose.
        apply(
            root,
            slice,
            &format!(
                "{{{},\"declare\":[{{\"subject\":\"inq-1\",\"question\":\"q\",\"blocking\":false}}]}}",
                envelope(root, slice, 1, "sub-seed")
            ),
            &|| {},
            &no_fault,
        )
        .unwrap();

        // EX-12: `dispose` is the only spelling of a disposition. The pre-effect
        // `record`/`adopt_record` annotation this fixture used to send reached
        // `Disposition::Adopted` without any authored effect at all, so it was
        // the weaker fixture for a test about effects surviving an abandoned
        // write.
        let checkpoint = format!(
            "{{{},\"declare\":[{{\"subject\":\"cp-1\",\"disposes\":\"inq-1\",\
             \"dispose\":{{\"form\":\"create\",\"kind\":\"decision\",\
             \"title\":\"Checkpointed decision\"}}}}]}}",
            envelope(root, slice, 2, "sub-cp")
        );

        let hook = || {
            std::fs::write(&doc, b"mid-invocation hand edit\n").unwrap();
        };
        let error = apply(root, slice, &checkpoint, &hook, &no_fault).unwrap_err();
        assert!(error.to_string().contains("does not advance"), "{error}");

        // The journalled effect REMAINS — that is the stated bound on rule 3's
        // guarantee, not a leak.
        let journal = read_journal(root, slice).unwrap();
        assert_eq!(journal.intents.len(), 1, "the intent was journalled first");
        assert_eq!(journal.intents[0].submission(), "sub-cp");
        assert_eq!(read_snapshot(root, slice).unwrap().run.revision, 2);

        // The retry resumes the same submission and produces NO duplicate.
        std::fs::remove_file(&doc).unwrap();
        apply(root, slice, &checkpoint, &|| {}, &no_fault).unwrap();
        let journal = read_journal(root, slice).unwrap();
        assert_eq!(journal.intents.len(), 1, "no duplicate intent on retry");
        let after = read_snapshot(root, slice).unwrap();
        assert_eq!(after.run.revision, 3, "the retry advanced the run");
        assert_eq!(after.checkpoint.intents.len(), 1);
    }

    /// VT-1 (SL-249) — a `create` disposition carrying `body`, applied ONCE
    /// (no abandoned write, no retry), lands the payload prose verbatim as the
    /// minted record's `.md` — DEC-086 step 5, through `entity::write_body`.
    #[test]
    fn create_disposition_body_is_written_verbatim_to_the_record() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);

        apply(
            root,
            slice,
            &format!(
                "{{{},\"declare\":[{{\"subject\":\"inq-1\",\"question\":\"q\",\"blocking\":false}}]}}",
                envelope(root, slice, 1, "sub-seed")
            ),
            &|| {},
            &no_fault,
        )
        .unwrap();

        let body = "# Checkpointed decision\n\nThe prose payload, verbatim.\n";
        let checkpoint = format!(
            "{{{},\"declare\":[{{\"subject\":\"cp-1\",\"disposes\":\"inq-1\",\
             \"dispose\":{{\"form\":\"create\",\"kind\":\"decision\",\
             \"title\":\"Checkpointed decision\",\"body\":{}}}}}]}}",
            envelope(root, slice, 2, "sub-cp"),
            serde_json::to_string(body).unwrap()
        );
        apply(root, slice, &checkpoint, &|| {}, &no_fault).unwrap();

        let after = read_snapshot(root, slice).unwrap();
        let record = after.checkpoint.intents[0]
            .reserved_record()
            .unwrap()
            .to_owned();
        let (kind, id) = crate::knowledge::resolve_ref(&record).unwrap();
        let name = format!("{id:03}");
        let md_path = root
            .join(kind.kind().dir)
            .join(&name)
            .join(format!("record-{name}.md"));
        assert_eq!(
            std::fs::read_to_string(&md_path).unwrap(),
            body,
            "the record's .md holds exactly the payload prose"
        );
    }

    // ── SL-249 PHASE-06: the filled mint ──────────────────────────────────

    /// A fixture with one inquiry node (`inq-1`) to dispose. The run sits at
    /// revision 2, which is the revision every checkpoint below declares against.
    fn fixture_with_node(root: &Path) -> u32 {
        let slice = fixture(root);
        apply(
            root,
            slice,
            &format!(
                "{{{},\"declare\":[{{\"subject\":\"inq-1\",\"question\":\"q\",\"blocking\":false}}]}}",
                envelope(root, slice, 1, "sub-seed")
            ),
            &|| {},
            &no_fault,
        )
        .unwrap();
        slice
    }

    /// A `create` disposition over `inq-1` at revision 2, carrying `facet`
    /// verbatim as JSON.
    fn facet_create(root: &Path, slice: u32, submission: &str, kind: &str, facet: &str) -> String {
        format!(
            "{{{},\"declare\":[{{\"subject\":\"cp-1\",\"disposes\":\"inq-1\",\
             \"dispose\":{{\"form\":\"create\",\"kind\":\"{kind}\",\
             \"title\":\"Checkpointed record\",\"facet\":{facet}}}}}]}}",
            envelope(root, slice, 2, submission)
        )
    }

    /// `EX-3`'s oracle: the refusal [`crate::knowledge::plan_facet_edits`] itself
    /// produces for this kind and raw edit, called DIRECTLY so the expected text
    /// is the function's own `Display` rather than a literal retyped here.
    ///
    /// This is deliberately not an independent oracle. The claim under test is
    /// `EX-3`'s — that admission calls the *same* function the CLI does and the
    /// shell has not retyped its message — not that the message is *correct*,
    /// which PHASE-04's unit tests own.
    fn refusal_of(kind: &str, field: &str, value: crate::knowledge::RawValue) -> String {
        let kind = crate::knowledge::RecordKind::from_str(kind, true).unwrap();
        crate::knowledge::plan_facet_edits(kind, &[crate::knowledge::RawEdit { field, value }])
            .expect_err("the raw edit is one plan_facet_edits refuses")
            .to_string()
    }

    /// The minted record's two tiers on disk, given its canonical ref.
    fn record_tiers(root: &Path, record: &str) -> (String, toml_edit::DocumentMut) {
        let (kind, id) = crate::knowledge::resolve_ref(record).unwrap();
        let toml_path = crate::knowledge::record_toml_path(root, kind, id);
        let prose = std::fs::read_to_string(toml_path.with_extension("md")).unwrap();
        let structured = std::fs::read_to_string(&toml_path)
            .unwrap()
            .parse()
            .unwrap();
        (prose, structured)
    }

    /// The record the run's single checkpoint intent reserved.
    fn minted_record(root: &Path, slice: u32) -> String {
        read_snapshot(root, slice).unwrap().checkpoint.intents[0]
            .reserved_record()
            .unwrap()
            .to_owned()
    }

    /// The payload digest `plan_checkpoints` derives for a `create` disposition
    /// carrying this facet, verbatim. Reads `MintPlan::payload_digest` — the one
    /// digest domain (`EX-5`, `D8`).
    fn digest_of(root: &Path, slice: u32, facet: &str) -> Option<Fingerprint> {
        let payload = facet_create(root, slice, "sub-cp", "decision", facet);
        let prior = read_snapshot(root, slice).unwrap();
        let request: ApplyRequest = serde_json::from_str(&payload).unwrap();
        plan_checkpoints(root, &prior, &request).unwrap()[0]
            .payload_digest
            .clone()
    }

    /// `VT-3` / `EX-5` (SL-249) — the payload digest covers the facet BY
    /// CONSTRUCTION, and covers it by *value* rather than by key order.
    ///
    /// The digest is `sha256(serde_json::to_string(declaration))` over the whole
    /// `Declaration`, so `CreateRecord.facet` joined the binding the moment the
    /// field existed — no enumeration was extended anywhere in this phase, which
    /// is the other half of `EX-5`. This test therefore could not stage a natural
    /// red: it passes on first run. Control `C2` is what gives it force —
    /// replacing `skip_serializing_if` with `skip_serializing` drops the field
    /// from the serde form, leaving the digest material, and this test is the
    /// thing that notices.
    ///
    /// The converse arm is `§5.3`'s second property: `facet` is a `BTreeMap`, so
    /// its serde form is key-ordered and a caller's key order cannot move the
    /// digest — the same guarantee
    /// [`a_retry_rebuilt_with_reordered_keys_still_resumes`] relies on one level up.
    #[test]
    fn the_payload_digest_covers_the_facet_by_value_not_by_key_order() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture_with_node(root);

        let one = digest_of(root, slice, "{\"choice\":\"take it\"}");
        assert!(one.is_some(), "a create disposition is digested");

        // Differing only in the facet's VALUE moves the digest.
        assert_ne!(
            one,
            digest_of(root, slice, "{\"choice\":\"leave it\"}"),
            "two payloads differing only in the facet digest differently"
        );

        // Differing only in the facet's KEY ORDER does not.
        assert_eq!(
            digest_of(
                root,
                slice,
                "{\"choice\":\"take it\",\"alternatives\":[\"a\",\"b\"]}"
            ),
            digest_of(
                root,
                slice,
                "{\"alternatives\":[\"a\",\"b\"],\"choice\":\"take it\"}"
            ),
            "the same facet in another key order digests identically"
        );
    }

    /// The prose and facet a filled `create` disposition carries below — named
    /// once so the payload and the assertions cannot drift apart (STD-001).
    const FILLED_BODY: &str = "# Checkpointed decision\n\nProse and facet, in one act.\n";
    const FILLED_CHOICE: &str = "the leaf-local wire type";
    const FILLED_ALTERNATIVES: [&str; 2] = ["name it RawValue", "name it FacetValue"];

    /// A `create` disposition over `inq-1` at revision 2 carrying prose AND a
    /// facet using BOTH wire value shapes — `choice` is a `Text` row,
    /// `alternatives` a `List` one.
    fn filled_create(root: &Path, slice: u32, submission: &str) -> String {
        format!(
            "{{{},\"declare\":[{{\"subject\":\"cp-1\",\"disposes\":\"inq-1\",\
             \"dispose\":{{\"form\":\"create\",\"kind\":\"decision\",\
             \"title\":\"Checkpointed decision\",\"body\":{},\"facet\":{{\
             \"choice\":{},\"alternatives\":{}}}}}}}]}}",
            envelope(root, slice, 2, submission),
            serde_json::to_string(FILLED_BODY).unwrap(),
            serde_json::to_string(FILLED_CHOICE).unwrap(),
            serde_json::to_string(&FILLED_ALTERNATIVES).unwrap(),
        )
    }

    /// The same facet, planned — what admission hands step 5 (`D-B`). `choice` is
    /// a parameter so a control can perturb one value.
    fn filled_edits(choice: &str) -> Vec<crate::knowledge::FacetEdit> {
        crate::knowledge::plan_facet_edits(
            crate::knowledge::RecordKind::Decision,
            &[
                crate::knowledge::RawEdit {
                    field: "choice",
                    value: crate::knowledge::RawValue::Text(choice.to_owned()),
                },
                crate::knowledge::RawEdit {
                    field: "alternatives",
                    value: crate::knowledge::RawValue::List(
                        FILLED_ALTERNATIVES
                            .iter()
                            .map(|it| (*it).to_owned())
                            .collect(),
                    ),
                },
            ],
        )
        .unwrap()
    }

    /// `EX-4` (SL-249) — step 5's facet write is idempotent on the same terms as
    /// its neighbours. Running step 5 a second time over the same record with the
    /// same validated edits leaves `record-NNN.toml` BYTE-IDENTICAL, and leaves
    /// the `List` row holding EXACTLY its declared elements — not doubled, which
    /// is the concrete failure an appending writer would produce.
    ///
    /// **Why this calls step 5 again directly rather than re-submitting.** A
    /// resumed submission does not re-enter step 5 at all, and the first
    /// assertion below pins that rather than arguing it: the abandoned-write
    /// window leaves the run's revision unmoved, but the mint has already run in
    /// full, so the intent is journalled at [`IntentState::Applied`] and
    /// `execute_mint`'s `intent.state() < IntentState::Applied` guard skips the
    /// step. A resume-shaped fixture would therefore assert byte-equality across
    /// a step that never ran twice — vacuous in the strongest sense. Calling
    /// [`apply_record_effects`] again is the property `EX-4` actually claims, and
    /// is what a crash between step 5 and the journal write would produce.
    #[test]
    fn step_five_is_idempotent_over_the_facet_it_writes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture_with_node(root);
        let doc = design_doc_path(root, slice);

        // The mint runs in full; the write is then abandoned in the pre-write
        // window, so the record survives and the run does not advance.
        let hook = || std::fs::write(&doc, b"mid-invocation hand edit\n").unwrap();
        apply(
            root,
            slice,
            &filled_create(root, slice, "sub-cp"),
            &hook,
            &no_fault,
        )
        .unwrap_err();
        std::fs::remove_file(&doc).unwrap();

        let journal = read_journal(root, slice).unwrap();
        assert_eq!(
            journal.intents[0].state(),
            IntentState::Applied,
            "step 5 already ran and was journalled, so a resumed submission SKIPS it"
        );
        let record = journal.intents[0].reserved_record().unwrap().to_owned();
        let (kind, id) = crate::knowledge::resolve_ref(&record).unwrap();
        let toml_path = crate::knowledge::record_toml_path(root, kind, id);
        // As a `String`, not a `Vec<u8>`: TOML is UTF-8 by definition, so the
        // comparison is byte-for-byte either way — but a failure prints the two
        // documents rather than two 700-element byte vectors, which is what makes
        // control `C1`'s diff legible.
        let after_mint = std::fs::read_to_string(&toml_path).unwrap();

        // Step 5, again, with the same validated edits.
        apply_record_effects(
            root,
            slice,
            &record,
            None,
            Some(FILLED_BODY),
            &filled_edits(FILLED_CHOICE),
        )
        .unwrap();

        let after_resume = std::fs::read_to_string(&toml_path).unwrap();
        assert_eq!(
            after_resume, after_mint,
            "a re-applied step 5 leaves the record's structured tier byte-identical"
        );
        let structured: toml_edit::DocumentMut = after_resume.parse().unwrap();
        let alternatives: Vec<&str> = structured["facet"]["alternatives"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(
            alternatives, FILLED_ALTERNATIVES,
            "the List row holds exactly its declared elements, not a doubled copy"
        );
    }

    /// `VT-1` / `EX-1` (SL-249) — ONE `apply`, one `create` disposition carrying
    /// `kind` + `title` + `body` + `facet`, and the record it mints already holds
    /// BOTH its prose and its `[facet]`. No follow-up write.
    ///
    /// `decision` so both wire value shapes ride in one payload: `choice` is a
    /// `Text` row and `alternatives` a `List` one.
    ///
    /// A NEW test, modelled on PHASE-01's
    /// [`create_disposition_body_is_written_verbatim_to_the_record`] rather than
    /// an extension of it — editing an existing test is `S2`.
    #[test]
    fn a_create_disposition_mints_a_record_holding_its_facet_and_its_prose() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture_with_node(root);

        apply(
            root,
            slice,
            &filled_create(root, slice, "sub-cp"),
            &|| {},
            &no_fault,
        )
        .unwrap();

        let (prose, structured) = record_tiers(root, &minted_record(root, slice));
        assert_eq!(
            prose, FILLED_BODY,
            "the record's .md holds exactly the payload prose"
        );
        assert_eq!(
            structured["facet"]["choice"].as_str().unwrap(),
            FILLED_CHOICE,
            "the Text row holds the declared value"
        );
        let alternatives: Vec<&str> = structured["facet"]["alternatives"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(
            alternatives, FILLED_ALTERNATIVES,
            "the List row holds exactly the declared elements"
        );
    }

    /// `VT-2` / `EX-2` / `EX-3` (SL-249) — a `create` disposition naming a facet
    /// field its kind does not own is refused at ADMISSION: before step 5's
    /// [`apply_record_effects`] runs, and before any id is reserved (`D5`).
    ///
    /// The whole of `D5`'s claim is asserted, not merely that a refusal occurred.
    /// The fourth assertion is the load-bearing one: it separates "was refused"
    /// from "was refused *before* reservation", which is `EX-2`'s second half and
    /// is untestable from the error alone.
    #[test]
    fn an_unknown_facet_field_is_refused_before_any_id_is_reserved() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture_with_node(root);
        let snapshot_path = crate::state::design_snapshot_path(root, slice);
        let before = std::fs::read(&snapshot_path).unwrap();

        // 1 — refused, carrying plan_facet_edits' own message.
        let error = apply(
            root,
            slice,
            &facet_create(root, slice, "sub-cp", "decision", "{\"nonesuch\":\"x\"}"),
            &|| {},
            &no_fault,
        )
        .unwrap_err();
        // `{:#}` — the whole chain, which is what the caller is shown: the
        // checkpoint context the shell adds, and under it the refusal itself.
        let error = format!("{error:#}");
        let expected = refusal_of(
            "decision",
            "nonesuch",
            crate::knowledge::RawValue::Text("x".to_owned()),
        );
        assert!(
            error.contains(&expected),
            "the wire error carries plan_facet_edits' refusal `{expected}`: {error}"
        );

        // 2 — the run did not move.
        assert_eq!(
            std::fs::read(&snapshot_path).unwrap(),
            before,
            "the snapshot is byte-identical"
        );
        assert_eq!(
            read_snapshot(root, slice).unwrap().run.revision,
            2,
            "no revision advance"
        );

        // 3 — nothing on disk: no record tree, and no journalled intent.
        assert!(
            !root
                .join(crate::knowledge::RecordKind::Decision.kind().dir)
                .exists(),
            "the refusal created no decision record directory"
        );
        assert!(
            read_journal(root, slice).unwrap().intents.is_empty(),
            "the refusal journalled no mint intent"
        );

        // 4 — no id was consumed: the next successful create takes the first free
        // one, which it could not do if the refused mint had reserved it.
        apply(
            root,
            slice,
            &facet_create(
                root,
                slice,
                "sub-ok",
                "decision",
                "{\"choice\":\"take it\"}",
            ),
            &|| {},
            &no_fault,
        )
        .unwrap();
        assert_eq!(
            read_snapshot(root, slice).unwrap().checkpoint.intents[0]
                .reserved_record()
                .unwrap(),
            crate::listing::canonical_id(crate::knowledge::RecordKind::Decision.prefix(), 1),
            "the first free id was still free"
        );
    }

    /// `EX-3` / `I7` (SL-249) — the rest of the admission refusal catalogue, each
    /// case inert.
    ///
    /// FIVE wire cases over THREE variants, re-derived from `knowledge.rs`
    /// rather than taken from a table: `UnknownField` twice (a kind owning other
    /// fields — the `VT-2` test above — and `concept`, which owns none,
    /// `DEC-173`), `BadToken` once, and `ShapeMismatch` on BOTH its arms (a
    /// `List` row given a scalar, a `Text` row given a list). The four here are
    /// the remainder.
    ///
    /// `BadToken` and `ShapeMismatch` are first reachable from THIS caller: the
    /// CLI surface cannot produce either, since clap catches an unknown flag
    /// earlier and a `Text` flag cannot receive a list.
    #[test]
    fn every_other_facet_refusal_the_wire_can_reach_leaves_the_run_inert() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture_with_node(root);
        let snapshot_path = crate::state::design_snapshot_path(root, slice);
        let before = std::fs::read(&snapshot_path).unwrap();

        let cases: [(&str, &str, &str, crate::knowledge::RawValue); 4] = [
            // b — a kind whose facet is empty by design.
            (
                "concept",
                "{\"anything\":\"x\"}",
                "anything",
                crate::knowledge::RawValue::Text("x".to_owned()),
            ),
            // c — a Closed row given a token its enum does not know.
            (
                "assumption",
                "{\"confidence\":\"wildly\"}",
                "confidence",
                crate::knowledge::RawValue::Text("wildly".to_owned()),
            ),
            // d — a List row given a scalar.
            (
                "decision",
                "{\"alternatives\":\"a string\"}",
                "alternatives",
                crate::knowledge::RawValue::Text("a string".to_owned()),
            ),
            // e — a Text row given a list.
            (
                "decision",
                "{\"choice\":[\"a\",\"b\"]}",
                "choice",
                crate::knowledge::RawValue::List(vec!["a".to_owned(), "b".to_owned()]),
            ),
        ];

        for (index, (kind, facet, field, value)) in cases.into_iter().enumerate() {
            let error = apply(
                root,
                slice,
                &facet_create(root, slice, &format!("sub-{index}"), kind, facet),
                &|| {},
                &no_fault,
            )
            .unwrap_err();
            let error = format!("{error:#}");
            let expected = refusal_of(kind, field, value);
            assert!(
                error.contains(&expected),
                "case {index} ({kind} {facet}) carries plan_facet_edits' refusal \
                 `{expected}`: {error}"
            );
            assert_eq!(
                std::fs::read(&snapshot_path).unwrap(),
                before,
                "case {index} ({kind} {facet}) left the snapshot byte-identical"
            );
        }
        assert!(
            read_journal(root, slice).unwrap().intents.is_empty(),
            "no refusal journalled a mint intent"
        );
    }

    /// VT-2 (SL-249) — the retry guard's refusal arm. A submission is journalled
    /// mid-mint; a retry under the SAME `submission_id` carrying a DIFFERENT
    /// payload is refused before any resumed effect.
    ///
    /// The window is real and not hypothetical: the abandoned write below leaves
    /// the run's revision unmoved, so the retry passes the CAS and is admitted as
    /// fresh — exactly the state in which, before the guard, a changed payload
    /// would have been written under an acceptance bound to the first one.
    ///
    /// Both halves are asserted. Checking the error alone would not prove the
    /// effect was skipped, so the record's own bytes and the snapshot's are
    /// compared before and after (DEC-083: the corpus is untouched by a refusal,
    /// never repaired).
    #[test]
    fn a_retry_carrying_a_different_payload_is_refused_before_resuming() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);
        let doc = design_doc_path(root, slice);

        apply(
            root,
            slice,
            &format!(
                "{{{},\"declare\":[{{\"subject\":\"inq-1\",\"question\":\"q\",\"blocking\":false}}]}}",
                envelope(root, slice, 1, "sub-seed")
            ),
            &|| {},
            &no_fault,
        )
        .unwrap();

        let checkpoint = |body: &str| {
            format!(
                "{{{},\"declare\":[{{\"subject\":\"cp-1\",\"disposes\":\"inq-1\",\
                 \"dispose\":{{\"form\":\"create\",\"kind\":\"decision\",\
                 \"title\":\"Checkpointed decision\",\"body\":{}}}}}]}}",
                envelope(root, slice, 2, "sub-cp"),
                serde_json::to_string(body).unwrap()
            )
        };

        // The mint runs in full; the write is then abandoned in the pre-write
        // window, so the intent and the record survive and the run does not move.
        let hook = || std::fs::write(&doc, b"mid-invocation hand edit\n").unwrap();
        let first = checkpoint("The prose the acceptance was bound to.\n");
        apply(root, slice, &first, &hook, &no_fault).unwrap_err();
        std::fs::remove_file(&doc).unwrap();

        let journal = read_journal(root, slice).unwrap();
        let record = journal.intents[0].reserved_record().unwrap().to_owned();
        let (kind, id) = crate::knowledge::resolve_ref(&record).unwrap();
        let md_path = crate::knowledge::record_toml_path(root, kind, id).with_extension("md");
        let snapshot_path = crate::state::design_snapshot_path(root, slice);
        let md_before = std::fs::read(&md_path).unwrap();
        let toml_before =
            std::fs::read(crate::knowledge::record_toml_path(root, kind, id)).unwrap();
        let snapshot_before = std::fs::read(&snapshot_path).unwrap();

        // Same submission, different prose.
        let error = apply(
            root,
            slice,
            &checkpoint("Different prose entirely.\n"),
            &|| {},
            &no_fault,
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("sub-cp") && error.contains(&record),
            "the refusal names the submission and the record it is mid-mint on: {error}"
        );

        assert_eq!(
            std::fs::read(&md_path).unwrap(),
            md_before,
            "the record's prose is untouched by the refusal"
        );
        assert_eq!(
            std::fs::read(crate::knowledge::record_toml_path(root, kind, id)).unwrap(),
            toml_before,
            "and so is its structured tier"
        );
        assert_eq!(
            std::fs::read(&snapshot_path).unwrap(),
            snapshot_before,
            "the snapshot is byte-identical"
        );
        assert_eq!(read_snapshot(root, slice).unwrap().run.revision, 2);

        // And the guard is not a wall: the payload it was journalled with still
        // resumes and completes (VT-3, arm one, end to end).
        apply(root, slice, &first, &|| {}, &no_fault).unwrap();
        assert_eq!(read_snapshot(root, slice).unwrap().run.revision, 3);
    }

    /// SL-259 PHASE-06 `EX-1` — the mint loop's own refusal, hoisted ahead of the
    /// mints.
    ///
    /// [`execute_mint`] runs once per plan **to completion**, and its step 1
    /// carries the SL-249 `D8` retry guard. So a batch whose SECOND plan fails
    /// that guard materialises the FIRST plan's record before it refuses — an
    /// authored write on a submission that was always going to be refused, from a
    /// predicate whose every input (the journal, the plan's payload digest)
    /// exists before the loop runs.
    ///
    /// `RV-365` `F-2` examined the pass-1/pass-2 axis and found no reachable
    /// differential refusal; it did not examine the loop. `design.md` `sec-6`'s
    /// "hoisting on principle, with no witness behind it" is true of that axis
    /// and not of this one.
    ///
    /// This is not a `SPEC-029` violation — the spec says in terms that the
    /// guarantee is *the run does not advance*, not that nothing was written. It
    /// is `DEC-250`'s hoist, and the only thing that makes it one: the check
    /// *can* run ahead of the mints, so it does.
    #[test]
    fn a_refused_mint_leaves_no_earlier_mints_record() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);
        let doc = design_doc_path(root, slice);

        apply(
            root,
            slice,
            &format!(
                "{{{},\"declare\":[{{\"subject\":\"inq-1\",\"question\":\"q1\",\"blocking\":false}},\
                 {{\"subject\":\"inq-2\",\"question\":\"q2\",\"blocking\":false}}]}}",
                envelope(root, slice, 1, "sub-seed")
            ),
            &|| {},
            &no_fault,
        )
        .unwrap();

        let checkpoint = |subject: &str, node: &str, body: &str| {
            format!(
                "{{\"subject\":\"{subject}\",\"disposes\":\"{node}\",\
                 \"dispose\":{{\"form\":\"create\",\"kind\":\"decision\",\
                 \"title\":\"Checkpointed decision\",\"body\":{}}}}}",
                serde_json::to_string(body).unwrap()
            )
        };
        let batch = |declarations: &str| {
            format!(
                "{{{},\"declare\":[{declarations}]}}",
                envelope(root, slice, 2, "sub-batch")
            )
        };

        // `cp-2` mints in full under `sub-batch`; the write is then abandoned in
        // the pre-write window, so its intent and its record survive and the run
        // does not advance — which is what lets the retry below be admitted.
        let hook = || std::fs::write(&doc, b"mid-invocation hand edit\n").unwrap();
        apply(
            root,
            slice,
            &batch(&checkpoint(
                "cp-2",
                "inq-2",
                "The prose the acceptance was bound to.\n",
            )),
            &hook,
            &no_fault,
        )
        .unwrap_err();
        std::fs::remove_file(&doc).unwrap();

        let records = root.join(crate::kinds::DECISION_KIND.dir);
        let minted = || std::fs::read_dir(&records).map_or(0, Iterator::count);
        let before = minted();

        // The same submission, now carrying a FRESH `cp-1` AHEAD of a `cp-2`
        // whose body has changed. `cp-1` has no journalled intent, so the loop
        // would mint it; `cp-2`'s guard is what refuses.
        let error = apply(
            root,
            slice,
            &batch(&format!(
                "{},{}",
                checkpoint(
                    "cp-1",
                    "inq-1",
                    "A record this submission was never going to keep.\n"
                ),
                checkpoint("cp-2", "inq-2", "Different prose entirely.\n")
            )),
            &|| {},
            &no_fault,
        )
        .unwrap_err()
        .to_string();

        assert!(
            error.contains("sub-batch"),
            "the refusal is the retry guard's, naming the submission: {error}"
        );
        assert_eq!(
            minted(),
            before,
            "the refused submission materialised no record for the plan ORDERED \
             AHEAD of the one that refused"
        );
        assert_eq!(
            read_snapshot(root, slice).unwrap().run.revision,
            2,
            "and the run did not advance"
        );
    }

    /// SL-259 PHASE-06 `VT-1` / `EX-3` — leg 1's promise, outside the named
    /// late-check window: a refused submission leaves the snapshot bytes, the
    /// revision and the receipts unchanged, journals no mint intent, and does
    /// **not** consume its `submission_id`.
    ///
    /// Quantified over a case table rather than pinned on one instance, and the
    /// table is drawn from the refusals this slice's own earlier phases added —
    /// so the hoist is shown to cover the checks PHASE-03 and PHASE-04 put in
    /// front of it, which is why leg 1 lands last despite being leg 1. Case `d`
    /// is the pre-existing class and the one that matters most: it refuses
    /// inside pass 1's `run::apply`, downstream of `plan_checkpoints`, where the
    /// walk and the wire types are already behind us.
    ///
    /// The snapshot file carries the revision, the receipts and the change log,
    /// so byte-identity covers three of the four claims at once. The fourth —
    /// non-consumption — no byte comparison can see, and asserting it by replay
    /// would be vacuous behind the journalled intent state
    /// (`mem.pattern.testing.replay-cannot-prove-idempotence-behind-a-state-guard`).
    /// It is asserted instead by sending a VALID payload under a refused
    /// submission's own id and watching the run advance: a consumed id would
    /// have come back `Admission::Resumed` with the run standing still.
    #[test]
    fn a_refused_submission_leaves_the_snapshot_bytes_unchanged() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture_with_node(root);
        let snapshot_path = crate::state::design_snapshot_path(root, slice);
        let before = std::fs::read(&snapshot_path).unwrap();

        let create = |extra: &str| {
            format!(
                "\"declare\":[{{\"subject\":\"cp-1\",\"disposes\":\"inq-1\",\
                 \"dispose\":{{\"form\":\"create\",\"kind\":\"decision\",\
                 \"title\":\"Checkpointed decision\"{extra}}}}}]"
            )
        };
        // (label, body, a fragment of the reason — so a case that refuses for
        // the WRONG reason fails rather than passing on the exit code alone.)
        let cases: [(&str, String, &str); 4] = [
            // a — PHASE-03 / ISS-333: a top-level key inside `ApplyRequest`'s
            // `#[serde(flatten)]` envelope, which `deny_unknown_fields` cannot
            // reach and a caller hand-authors.
            (
                "unknown top-level key",
                "\"stagge\":{\"to\":\"shaping\"}".to_owned(),
                "stagge",
            ),
            // b — PHASE-03 / ISS-328: a key nested inside `CreateRecord`.
            (
                "unknown nested key",
                create(",\"boddy\":\"prose\""),
                "boddy",
            ),
            // c — PHASE-04 / ISS-327: a key honoured only where the subject is
            // absent, sent against a node the run already holds.
            (
                "key inert at the subject's state",
                "\"declare\":[{\"subject\":\"inq-1\",\
                 \"provenance\":{\"provenance\":\"user-directed\"}}]"
                    .to_owned(),
                "provenance",
            ),
            // d — the pre-existing class, refused by pass 1 itself rather than
            // by the walk or by serde.
            (
                "unknown node",
                "\"declare\":[{\"subject\":\"cp-1\",\"disposes\":\"inq-9\",\
                 \"dispose\":{\"form\":\"create\",\"kind\":\"decision\",\
                 \"title\":\"T\"}}]"
                    .to_owned(),
                "inq-9",
            ),
        ];

        for (index, (label, body, reason)) in cases.iter().enumerate() {
            let error = apply(
                root,
                slice,
                &format!(
                    "{{{},{body}}}",
                    envelope(root, slice, 2, &format!("sub-{index}"))
                ),
                &|| {},
                &no_fault,
            )
            .unwrap_err();
            let error = format!("{error:#}");
            assert!(
                error.contains(reason),
                "`{label}` refuses for its own reason (`{reason}`): {error}"
            );
            assert_eq!(
                std::fs::read(&snapshot_path).unwrap(),
                before,
                "`{label}` left the snapshot byte-identical — revision, receipts \
                 and change log alike"
            );
            assert!(
                read_journal(root, slice).unwrap().intents.is_empty(),
                "`{label}` journalled no mint intent"
            );
        }

        // The half byte-identity cannot see. `sub-0` was refused above; it is
        // still spendable, so the refusal consumed nothing.
        apply(
            root,
            slice,
            &format!(
                "{{{},\"declare\":[{{\"subject\":\"inq-2\",\"question\":\"q\",\"blocking\":false}}]}}",
                envelope(root, slice, 2, "sub-0")
            ),
            &|| {},
            &no_fault,
        )
        .unwrap();
        assert_eq!(
            read_snapshot(root, slice).unwrap().run.revision,
            3,
            "a refused submission_id is not consumed: the same id spends fresh"
        );
    }

    /// VT-3 (SL-249), arm two, end to end — a retry that rebuilt the same
    /// declaration with its JSON keys in another order resumes and completes.
    ///
    /// The unit pin for this lives beside `RecoveryIntent`; this is the arm that
    /// catches digesting the *raw request text*, which only exists here. A
    /// legitimate re-send must not be refused for key order.
    #[test]
    fn a_retry_rebuilt_with_reordered_keys_still_resumes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);
        let doc = design_doc_path(root, slice);

        apply(
            root,
            slice,
            &format!(
                "{{{},\"declare\":[{{\"subject\":\"inq-1\",\"question\":\"q\",\"blocking\":false}}]}}",
                envelope(root, slice, 1, "sub-seed")
            ),
            &|| {},
            &no_fault,
        )
        .unwrap();

        let sent = format!(
            "{{{},\"declare\":[{{\"subject\":\"cp-1\",\"disposes\":\"inq-1\",\
             \"dispose\":{{\"form\":\"create\",\"kind\":\"decision\",\
             \"title\":\"T\",\"body\":\"prose\"}}}}]}}",
            envelope(root, slice, 2, "sub-cp")
        );
        let hook = || std::fs::write(&doc, b"mid-invocation hand edit\n").unwrap();
        apply(root, slice, &sent, &hook, &no_fault).unwrap_err();
        std::fs::remove_file(&doc).unwrap();

        // The same declaration, rebuilt: every value identical, every key moved.
        let rebuilt = format!(
            "{{{},\"declare\":[{{\"dispose\":{{\"body\":\"prose\",\"title\":\"T\",\
             \"kind\":\"decision\",\"form\":\"create\"}},\"disposes\":\"inq-1\",\
             \"subject\":\"cp-1\"}}]}}",
            envelope(root, slice, 2, "sub-cp")
        );
        assert_ne!(sent, rebuilt, "the bytes differ; the declaration does not");
        apply(root, slice, &rebuilt, &|| {}, &no_fault).unwrap();
        assert_eq!(read_snapshot(root, slice).unwrap().run.revision, 3);
    }

    /// VT-3 (SL-249 PHASE-02, EX-5) — the `SL-248` replay, end to end.
    ///
    /// Six checkpoint dispositions sent a record's prose as a top-level `body`,
    /// which is *section* prose and inert at a `cp-` subject. All six were
    /// admitted and the prose was discarded without a word (`ISS-318`
    /// observation 2). Now the same payload is refused before anything is
    /// reserved, and the refusal names the key the caller wanted.
    ///
    /// The anecdote, not the criterion: `EX-4`'s generated matrix is what proves
    /// the whole field set, and this cell does not stand in for it. What only
    /// this test can show is that the refusal reaches the shell's caller ahead of
    /// the mint — the run does not advance and no record is created.
    #[test]
    fn a_checkpoint_carrying_section_prose_is_refused_before_anything_is_minted() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);

        apply(
            root,
            slice,
            &format!(
                "{{{},\"declare\":[{{\"subject\":\"inq-1\",\"question\":\"q\",\"blocking\":false}}]}}",
                envelope(root, slice, 1, "sub-seed")
            ),
            &|| {},
            &no_fault,
        )
        .unwrap();

        let payload = format!(
            "{{{},\"declare\":[{{\"subject\":\"cp-1\",\"disposes\":\"inq-1\",\
             \"body\":\"## The two candidate sites\\n\",\
             \"dispose\":{{\"form\":\"create\",\"kind\":\"decision\",\"title\":\"T\"}}}}]}}",
            envelope(root, slice, 2, "sub-cp")
        );
        let refused = apply(root, slice, &payload, &|| {}, &no_fault)
            .unwrap_err()
            .to_string();

        assert!(
            refused.contains("`body` is inert at cp-1"),
            "the refusal names the key and the subject: {refused}"
        );
        assert!(
            refused.contains("`sec-` subjects"),
            "and the kind that honours it: {refused}"
        );
        assert!(
            refused.contains("dispose.create.body"),
            "and the key the caller wanted, which PHASE-01 made real: {refused}"
        );

        let after = read_snapshot(root, slice).unwrap();
        assert_eq!(after.run.revision, 2, "the run does not advance");
        assert!(
            !root.join(".doctrine").join("knowledge").exists(),
            "the refusal precedes the mint, so no id was reserved and no record \
             materialised"
        );
    }

    // ── ObservedFact::GovernanceEdges (SL-244 EX-10, VT-4) ────────────────

    /// A `governed_by` edge — the label-only half of the projected set.
    fn governs(target: &str) -> RelationEdge {
        RelationEdge::new(RelationLabel::GovernedBy, target.to_owned())
    }

    /// A `references` edge in the given role.
    fn refers(role: Role, target: &str) -> RelationEdge {
        RelationEdge::with_role(RelationLabel::References, Some(role), target.to_owned())
    }

    /// EX-10 fixes the encoding, so one test asserts the bytes rather than only
    /// the equalities the other tests compare. Whole lines sorted ascending,
    /// LF-terminated, `-` where an edge carries no role.
    #[test]
    fn governance_edge_material_is_kind_role_target_lines() {
        assert_eq!(
            governance_edge_material(&[
                refers(Role::Concerns, "ADR-016"),
                governs("ADR-004"),
                governs("POL-002"),
            ]),
            "governed_by - ADR-004\ngoverned_by - POL-002\nreferences concerns ADR-016\n"
        );
    }

    /// VT-4 — two edge sets with the same members added in different orders
    /// fingerprint equal. Sorting whole lines is what makes the fact one about
    /// the *set*: two runs that added the same edges in different orders must
    /// agree, or the fact expires for no reason.
    #[test]
    fn governance_edge_projection_is_order_independent() {
        let one = [
            governs("ADR-004"),
            refers(Role::Concerns, "ADR-016"),
            governs("POL-002"),
        ];
        let other = [
            governs("POL-002"),
            governs("ADR-004"),
            refers(Role::Concerns, "ADR-016"),
        ];
        assert_eq!(
            governance_edge_material(&one),
            governance_edge_material(&other)
        );
    }

    /// VT-4 — kind and role are load-bearing. Swapping `governed_by ADR-004`
    /// for `references(concerns) ADR-004` moves the fingerprint; a `references`
    /// edge in any *other* role is outside the projection and leaves it alone.
    #[test]
    fn kind_and_role_are_observed() {
        let governed = [governs("ADR-004")];
        assert_ne!(
            governance_edge_material(&governed),
            governance_edge_material(&[refers(Role::Concerns, "ADR-004")]),
            "swapping the kind must move the fingerprint"
        );
        assert_eq!(
            governance_edge_material(&governed),
            governance_edge_material(&[
                governs("ADR-004"),
                refers(Role::Implements, "REQ-059"),
                refers(Role::OriginatesFrom, "IMP-398"),
            ]),
            "a references edge in any other role leaves the projection satisfied"
        );
    }

    /// VT-4 — an empty sweep expires when the first edge appears. The empty
    /// projection is a real observation (an edgeless slice), not an absent one,
    /// so it has to differ from every non-empty one.
    #[test]
    fn an_empty_projection_differs_from_the_first_edge() {
        assert_eq!(governance_edge_material(&[]), "");
        assert_ne!(
            governance_edge_material(&[]),
            governance_edge_material(&[governs("ADR-004")])
        );
    }

    /// VT-4 — an unobservable fact reads as CHANGED, and the shell says so by
    /// omitting it: a slice whose record cannot be read observes *nothing*, and
    /// the pure layer refuses an act whose rule names a fact it was not given.
    /// The fixture's slice tree carries a run but no `slice-NNN.toml`.
    #[test]
    fn an_unreadable_slice_record_observes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let slice = fixture(root);
        assert!(
            crate::slice::relation_edges(root, slice).is_err(),
            "the fixture has no slice record to read"
        );
        assert_eq!(
            observed_facts(root, slice),
            design_run::gate::ObservedFacts::default()
        );
    }

    /// `VT-1` — every condition has a narrative asset, the corpus has no
    /// orphan, and the publication manifest names exactly the same set.
    ///
    /// Three enumerations that must agree: the generated condition vocabulary,
    /// the `install/` corpus on disk, and the manifest's rows. The vocabulary
    /// is the authority and the other two are checked against it, so a retired
    /// condition fails from either side — a file left behind, or a row naming
    /// something no longer generated.
    ///
    /// Read from **disk** rather than the embed, on
    /// `assert_unprojected_install_assets_are_published`'s terms: `install/`
    /// is a `debug-embed` RustEmbed root with no rerun-if-changed, so an
    /// incremental build over a corpus edit would false-green a gate that read
    /// the compiled embed.
    ///
    /// The reverse reachability direction — that every asset here is published
    /// at all — is already held by that existing gate and needs no test here.
    ///
    /// This test's subject is the corpus while its host is a command that reads
    /// assets one key at a time; `IMP-399` carries the extraction of this
    /// module's four asset-reading section builders, to be judged on its own
    /// merits rather than on this one test's placement.
    #[test]
    fn every_condition_has_an_asset_and_no_orphan() {
        use design_run::gate::Condition;

        // Derived from the store, not spelled again: `design-prompts/conditions`
        // has one source, and it is `design_run::prompt` (STD-001).
        let prefix = format!("{}/", design_run::prompt::contract_store());
        let prefix = prefix.as_str();

        let expected: std::collections::BTreeSet<String> = Condition::ALL
            .into_iter()
            .map(Condition::contract_asset_key)
            .collect();
        // The hollow-pass guard: a set-equality test over an empty prefix
        // filter is green on both sides. The corpus must be the vocabulary's
        // size, and the vocabulary must not be empty.
        assert_eq!(
            expected.len(),
            Condition::ALL.len(),
            "one key per condition"
        );
        assert!(!expected.is_empty(), "the vocabulary is non-empty");

        let corpus: std::collections::BTreeSet<String> =
            crate::asset_source::install_asset_keys_from_disk()
                .into_iter()
                .filter(|key| key.starts_with(prefix))
                .collect();
        assert_eq!(
            corpus, expected,
            "the narrative corpus is set-equal to the generated vocabulary"
        );

        let manifest = crate::publication::PublicationManifest::admit(
            &crate::asset_source::publication_manifest_bytes_from_disk(),
        )
        .expect("shipped publication manifest admits from disk");
        let published: std::collections::BTreeSet<String> = manifest
            .entries()
            .iter()
            .map(|entry| entry.address().as_str().to_owned())
            .filter(|address| address.starts_with(prefix))
            .collect();
        assert_eq!(
            published, expected,
            "the manifest's rows for the prefix are set-equal to the vocabulary"
        );

        // Address and backing diverge in general (storage independence), so the
        // backing side is asserted rather than inferred from the addresses.
        for key in &expected {
            assert!(
                manifest.declares_backing(key),
                "{key} is published by backing, not only addressed"
            );
        }
    }

    // --- sec-8 pin 5: the injected extern region ---------------------------
    //
    // Sited here and not in `src/design_run/tests.rs` (which `plan.toml`'s
    // `VT-1` names) for a mechanical reason: the pin cannot be written without
    // naming `crate::knowledge` *and* `crate::commands::design`, and
    // `tests/architecture_layering.rs` walks `src/design_run/tests.rs` as
    // production — its first non-comment line is `#![expect(…)]`, not
    // `#[cfg(test)]`, so `skip_cfg_test_file` does not skip it. The edge would
    // be leaf → command. This module is `#[cfg(test)]` and already command
    // tier, so the collector skips it outright.

    use crate::knowledge::{FieldShape, RecordKind, facet_fields};

    /// One list, two uses: the array the pin enumerates, **and** a match rustc
    /// must find exhaustive. An eighth [`RecordKind`] is therefore a build
    /// failure *here* — which comparing against the kinds' hand-maintained
    /// `ALL` array could never be, because that is the very array
    /// [`extern_contracts`] itself iterates, so the pin would have agreed with
    /// the builder about a kind both had dropped (`sec-3`, `sec-8` pin 5).
    /// Naming that array anywhere in these tests is the failure mode.
    ///
    /// The instrument is `payload_variants!`'s `_pin`, transposed onto a
    /// knowledge-tier enum. `_pin` is never called; its exhaustiveness is the
    /// whole point, and the leading underscore is what keeps `dead_code` quiet.
    macro_rules! every_record_kind {
        ($($variant:ident),+ $(,)?) => {{
            const fn _pin(kind: RecordKind) {
                match kind {
                    $(RecordKind::$variant => ()),+
                }
            }
            [$(RecordKind::$variant),+]
        }};
    }

    /// The oracle: every kind `RecordKind` declares, named once.
    const DECLARED_RECORD_KINDS: [RecordKind; 7] = every_record_kind!(
        Assumption, Decision, Question, Constraint, Evidence, Hypothesis, Concept,
    );

    /// `sec-8` pin 5, first equality — the row tokens **are** the kind tokens.
    ///
    /// The two count assertions are not decoration: a set equality is blind to a
    /// duplicated row, and every per-row loop in the sibling test below passes
    /// vacuously over an empty `rows`. `concept` contributes a legitimate row
    /// with **zero** keys (`CONCEPT_FACET_FIELDS = &[]`), so "every row has
    /// keys" would be false and the total-key count is the only non-vacuity
    /// available.
    #[test]
    fn the_selector_tables_rows_are_exactly_the_declared_record_kinds() {
        let table = extern_contracts().knowledge_record;

        let expected: std::collections::BTreeSet<&str> =
            DECLARED_RECORD_KINDS.iter().map(|k| k.as_str()).collect();
        let actual: std::collections::BTreeSet<&str> =
            table.rows.iter().map(|row| row.token).collect();
        assert_eq!(
            actual,
            expected,
            "row tokens disagree with the declared kinds: in the table only {:?}, \
             declared only {:?}",
            actual.difference(&expected).collect::<Vec<_>>(),
            expected.difference(&actual).collect::<Vec<_>>(),
        );

        assert_eq!(
            table.rows.len(),
            DECLARED_RECORD_KINDS.len(),
            "one row per declared kind, no duplicates: {:?}",
            table.rows.iter().map(|row| row.token).collect::<Vec<_>>(),
        );

        let declared_keys: usize = DECLARED_RECORD_KINDS
            .iter()
            .map(|kind| facet_fields(*kind).len())
            .sum();
        let supplied_keys: usize = table.rows.iter().map(|row| row.keys.len()).sum();
        assert_eq!(
            supplied_keys, declared_keys,
            "the table carries every declared facet field — the evidence count \
             behind the per-row verdicts"
        );
    }

    /// `sec-8` pin 5, second equality — mapping fidelity, compared against
    /// `knowledge`'s tables directly rather than against the builder that read
    /// them.
    ///
    /// The shape/type correspondence is asserted as a match over the **pair**,
    /// so this test states the mapping independently instead of reconstructing
    /// it: a `Closed` field that arrived as `Text` falls to the mismatch arm,
    /// and a `Closed` field whose vocabulary was swapped for another of the same
    /// length fails the slice equality inside its arm.
    #[test]
    fn each_rows_keys_are_that_kinds_facet_fields_in_template_order() {
        let table = extern_contracts().knowledge_record;

        assert_eq!(
            table.source,
            ExternRegion::KnowledgeRecord.label(),
            "the table names the region it supplies"
        );
        assert_eq!(
            table.unknown_keys,
            UnknownKeys::Refused,
            "an unknown facet key is refused before the mint, not stored"
        );

        for row in &table.rows {
            let kind = DECLARED_RECORD_KINDS
                .iter()
                .find(|kind| kind.as_str() == row.token)
                .copied()
                .unwrap_or_else(|| panic!("row token `{}` is not a record kind", row.token));
            let fields = facet_fields(kind);

            assert_eq!(
                row.keys.iter().map(|key| key.key).collect::<Vec<_>>(),
                fields.iter().map(|field| field.name).collect::<Vec<_>>(),
                "`{}`'s keys are its facet fields, in template order",
                row.token,
            );

            for (key, field) in row.keys.iter().zip(fields) {
                assert_eq!(
                    key.presence,
                    Presence::Optional,
                    "`{}`.`{}` is omissible — no facet field is ever compelled",
                    row.token,
                    field.name,
                );
                match (field.shape, key.ty) {
                    (FieldShape::Text | FieldShape::Date, WireType::Text) => {}
                    (FieldShape::List, WireType::Seq(&WireType::Text)) => {}
                    (FieldShape::Closed(known), WireType::Token(TokenSource::Fixed(tokens))) => {
                        assert_eq!(
                            tokens, known,
                            "`{}`.`{}` carries that field's own vocabulary, unretyped",
                            row.token, field.name,
                        );
                    }
                    (shape, ty) => panic!(
                        "`{}`.`{}`: {shape:?} was mapped to {ty:?}",
                        row.token, field.name,
                    ),
                }
            }
        }
    }
}
