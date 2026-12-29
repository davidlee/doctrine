// SPDX-License-Identifier: GPL-3.0-only
//! `doctrine knowledge` — durable knowledge records (assumption / decision /
//! question / constraint), each a numeric directory under
//! `.doctrine/knowledge/<kind>/` holding a sister `record-NNN.toml` (structured,
//! queried metadata), a scaffolded `record-NNN.md` prose body, and an `NNN-slug`
//! symlink alias — the `backlog.rs` structural twin (design SL-059 §5).
//!
//! Seven `RecordKind`s ride seven `entity::Kind`s over the same kind-blind engine,
//! each its own tree + reservation namespace (`ASM-001` and `DEC-001` coexist —
//! the counters are independent). The subtypes diverge in their prefix, status
//! vocabulary, and the typed `[facet]` they carry.
//!
//! This module owns the *knowledge-specific* parts — the seven `Kind`s, the
//! per-kind status vocabularies (data, not an enum), the typed facet enum-of-
//! structs, the shared `Evidence`, the three closed facet value-enums, the
//! three-layer tolerant parse (`RawRecordToml` + a kind-blind superset `RawFacet`
//! → `validate` dispatches on `record_kind` → the typed `RecordFacet`, with the
//! `""`/`[]` → absent seam), and the per-kind scaffold templates. The kind-
//! agnostic engine is `crate::entity` (unchanged — seven new scaffold callers).
//!
//! All phases landed — every production symbol has a real consumer. The only
//! non-production code is the hand-emit render subtree below (VT-1's byte-stable
//! round-trip check), which is `#[cfg(test)]`-gated at each fn rather than masked
//! by a blanket module suppression (mem.pattern.lint.dead-code-expect-vs-cfg-test):
//! production writes go through `render_record_toml_seed` (template) +
//! `dep_seq::set_authored_status` (`toml_edit`).

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::dtoml;
use crate::entity::{self, Artifact, Fileset, Inputs, Kind, MaterialiseRequest, ScaffoldCtx};
use crate::listing::{self, Format, ListArgs};
// `knowledge` -> `selection` is command -> leaf (ADR-001, DEC-274): the composed
// read consumes the one type it shares with `relation_graph`, and neither peer
// imports the other.
use crate::selection::SelectedRecord;
use crate::tomlfmt::toml_string;
// `toml_array_inner` is spliced only by the test-only hand-emit render subtree
// (production list-writes go via the template seed), so its import is `#[cfg(test)]`.
#[cfg(test)]
use crate::test_support::SCHEMA_KNOWLEDGE;
#[cfg(test)]
use crate::tomlfmt::toml_array_inner;

/// The toml/md file stem — shared by all seven kinds (`record-NNN.toml`). Distinct
/// from each `Kind.prefix` (`ASM`/`DEC`/…) and from the per-kind tree dirs.
const RECORD_STEM: &str = "record";

// ---------------------------------------------------------------------------
// The discriminator + its seven engine `Kind`s
// ---------------------------------------------------------------------------

/// Which knowledge record this is. Closed set; kebab serde (round-trips the
/// toml's `record_kind`) and `clap::ValueEnum` (the `knowledge new` positional,
/// PHASE-03). Selects the tree, prefix, status vocabulary, and scaffold. Fixed at
/// capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum RecordKind {
    Assumption,
    Decision,
    Question,
    Constraint,
    Evidence,
    Hypothesis,
    Concept,
}

/// The seven knowledge-record identity kinds — each its own tree + reservation
/// namespace. The identity values live in the leaf `kinds` module (SL-204
/// PHASE-02); re-exported here so `RecordKind::kind` and every call site stay put.
pub(crate) use crate::kinds::{
    ASSUMPTION_KIND, CONCEPT_KIND, CONSTRAINT_KIND, DECISION_KIND, EVIDENCE_KIND, HYPOTHESIS_KIND,
    QUESTION_KIND,
};

impl RecordKind {
    /// The engine `Kind` for this record kind — the single source of its tree +
    /// prefix + scaffold.
    pub(crate) const fn kind(self) -> &'static Kind {
        match self {
            RecordKind::Assumption => &ASSUMPTION_KIND,
            RecordKind::Decision => &DECISION_KIND,
            RecordKind::Question => &QUESTION_KIND,
            RecordKind::Constraint => &CONSTRAINT_KIND,
            RecordKind::Evidence => &EVIDENCE_KIND,
            RecordKind::Hypothesis => &HYPOTHESIS_KIND,
            RecordKind::Concept => &CONCEPT_KIND,
        }
    }

    /// The fileset renderer for this record kind, passed to `materialise` alongside
    /// [`kind`](Self::kind) (the scaffold fn was evicted from `Kind`, SL-204). The
    /// non-capturing closures coerce to `entity::Scaffold` fn pointers.
    pub(crate) const fn scaffold(self) -> entity::Scaffold {
        match self {
            RecordKind::Assumption => |c| record_scaffold(RecordKind::Assumption, c),
            RecordKind::Decision => |c| record_scaffold(RecordKind::Decision, c),
            RecordKind::Question => |c| record_scaffold(RecordKind::Question, c),
            RecordKind::Constraint => |c| record_scaffold(RecordKind::Constraint, c),
            RecordKind::Evidence => |c| record_scaffold(RecordKind::Evidence, c),
            RecordKind::Hypothesis => |c| record_scaffold(RecordKind::Hypothesis, c),
            RecordKind::Concept => |c| record_scaffold(RecordKind::Concept, c),
        }
    }

    /// The canonical-id prefix (`ASM`/`DEC`/`QUE`/`CON`), read off the `Kind` so
    /// the prefix is never hardcoded twice.
    pub(crate) const fn prefix(self) -> &'static str {
        self.kind().prefix
    }

    /// What a record of this kind asserts, in one line.
    pub(crate) const fn meaning(self) -> &'static str {
        match self {
            RecordKind::Assumption => "Proceeding as if X: a premise not yet validated.",
            RecordKind::Decision => "We chose X over Y (scoped or operational).",
            RecordKind::Question => "Unresolved: needs an answer.",
            RecordKind::Constraint => "Bound by X: an externally imposed limit.",
            RecordKind::Evidence => "Observed X: a citable observation.",
            RecordKind::Hypothesis => "A testable claim, awaiting evidence.",
            RecordKind::Concept => "A stable mental model or term; its content is its body.",
        }
    }

    /// The kebab `record_kind` string written to `record-NNN.toml` (matches the
    /// serde rename). Pure; the render mirror for the stored discriminator.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            RecordKind::Assumption => "assumption",
            RecordKind::Decision => "decision",
            RecordKind::Question => "question",
            RecordKind::Constraint => "constraint",
            RecordKind::Evidence => "evidence",
            RecordKind::Hypothesis => "hypothesis",
            RecordKind::Concept => "concept",
        }
    }

    /// The canonical ref for an id in this kind's namespace (`ASM-007`) — the
    /// print of `knowledge new` and the inverse of `from_prefix`.
    pub(crate) fn canonical_id(self, id: u32) -> String {
        listing::canonical_id(self.prefix(), id)
    }

    /// Resolve a canonical-id prefix back to its kind (`knowledge show <ID>`
    /// auto-detect, PHASE-03). Prefixes come from the `Kind`s — the single source;
    /// the kind set is `RecordKind::ALL` (one declaration, not a second copy).
    pub(crate) fn from_prefix(prefix: &str) -> Option<Self> {
        RecordKind::ALL.into_iter().find(|k| k.prefix() == prefix)
    }

    /// The seeded default status — the FIRST element of the kind's vocabulary (the
    /// seed convention, §5). The single source the scaffold template literal mirrors;
    /// the F-A2 seed-status anti-drift guard test pins the two together — its only
    /// caller (the template bakes the literal at runtime), hence `#[cfg(test)]`.
    #[cfg(test)]
    pub(crate) fn default_status(self) -> &'static str {
        statuses(self).first().copied().unwrap_or_default()
    }

    /// Whether `status` is a terminal status for this record kind (D2). An
    /// already-terminal record is not status-flipped during supersession — an
    /// already-`validated` assumption stays `validated`; an `open` question becomes
    /// `obsolete`. Delegates to the per-kind terminal set; an out-of-vocab token is
    /// conservatively treated as terminal (decline to flip unknown status).
    pub(crate) fn is_terminal(self, status: &str) -> bool {
        terminal(self).contains(&status)
    }

    /// Every kind in DECLARATION order — the single source for the cross-kind
    /// `list` read (each tree in turn) and the prefix round-trip.
    pub(crate) const ALL: [RecordKind; 7] = [
        RecordKind::Assumption,
        RecordKind::Decision,
        RecordKind::Question,
        RecordKind::Constraint,
        RecordKind::Evidence,
        RecordKind::Hypothesis,
        RecordKind::Concept,
    ];
}

// ---------------------------------------------------------------------------
// Status vocabulary — data-driven (L1); hide-set distinct from the partition
// ---------------------------------------------------------------------------

/// The assumption status vocabulary; `held` is the seed (first element). `pub(crate)`
/// — read by the PHASE-02 priority-partition canaries.
pub(crate) const ASSUMPTION_STATUSES: &[&str] =
    &["held", "testing", "validated", "invalidated", "obsolete"];
/// The decision status vocabulary; `proposed` is the seed.
pub(crate) const DECISION_STATUSES: &[&str] = &["proposed", "accepted", "rejected", "superseded"];
/// The question status vocabulary; `open` is the seed.
pub(crate) const QUESTION_STATUSES: &[&str] = &["open", "answered", "obsolete"];
/// The constraint status vocabulary; `active` is the seed.
pub(crate) const CONSTRAINT_STATUSES: &[&str] = &["active", "waived", "superseded", "retired"];
/// The evidence status vocabulary; `captured` is the seed.
pub(crate) const EVIDENCE_STATUSES: &[&str] = &[
    "captured",
    "disputed",
    "confirmed",
    "retracted",
    "superseded",
];
/// The hypothesis status vocabulary; `proposed` is the seed.
pub(crate) const HYPOTHESIS_STATUSES: &[&str] = &["proposed", "confirmed", "refuted"];
/// The concept status vocabulary; `draft` is the seed.
pub(crate) const CONCEPT_STATUSES: &[&str] = &["draft", "active", "retired"];

/// The default-list HIDE-set (settled states only) — NOT the full vocab, and NOT
/// the priority partition's terminal set. Drives `listing::retain` (PHASE-03).
const ASSUMPTION_HIDDEN: &[&str] = &["validated", "invalidated", "obsolete"];
/// `accepted` deliberately stays visible (a live decision is not settled-away).
const DECISION_HIDDEN: &[&str] = &["rejected", "superseded"];
const QUESTION_HIDDEN: &[&str] = &["answered", "obsolete"];
const CONSTRAINT_HIDDEN: &[&str] = &["waived", "superseded", "retired"];
/// Settled evidence — confirmed is visible by default (terminal but not hidden).
const EVIDENCE_HIDDEN: &[&str] = &["retracted", "superseded"];
/// Settled hypothesis — confirmed and refuted both terminal, both hidden.
const HYPOTHESIS_HIDDEN: &[&str] = &["confirmed", "refuted"];
/// Settled concept — retired is terminal and hidden.
const CONCEPT_HIDDEN: &[&str] = &["retired"];

/// The per-kind terminal status sets (D2, SL-097 PHASE-01) — distinct from the
/// hide-set: `accepted` (decision) is terminal but not hidden. Each is a subset of
/// the kind's status vocabulary. An already-terminal record is not flipped during
/// supersession.
const ASSUMPTION_TERMINAL: &[&str] = &["validated", "invalidated", "obsolete"];
const DECISION_TERMINAL: &[&str] = &["accepted", "rejected", "superseded"];
const QUESTION_TERMINAL: &[&str] = &["answered", "obsolete"];
const CONSTRAINT_TERMINAL: &[&str] = &["waived", "superseded", "retired"];
/// Terminal evidence statuses — confirmed is deliberately NOT terminal.
const EVIDENCE_TERMINAL: &[&str] = &["retracted", "superseded"];
/// Terminal hypothesis statuses — both confirmed and refuted are terminal.
const HYPOTHESIS_TERMINAL: &[&str] = &["confirmed", "refuted"];
/// Terminal concept status — retired is terminal.
const CONCEPT_TERMINAL: &[&str] = &["retired"];

/// The kind's status vocabulary + known-set — the single source `default_status`,
/// the PHASE-02 partition, and the PHASE-03 `--status` validator read.
pub(crate) fn statuses(k: RecordKind) -> &'static [&'static str] {
    match k {
        RecordKind::Assumption => ASSUMPTION_STATUSES,
        RecordKind::Decision => DECISION_STATUSES,
        RecordKind::Question => QUESTION_STATUSES,
        RecordKind::Constraint => CONSTRAINT_STATUSES,
        RecordKind::Evidence => EVIDENCE_STATUSES,
        RecordKind::Hypothesis => HYPOTHESIS_STATUSES,
        RecordKind::Concept => CONCEPT_STATUSES,
    }
}

/// Refuse a token that is not in `kind`'s own status vocabulary — the check
/// `set_record_status` carried inline and `settle` needs *before* it opens the
/// document (SL-249 EN-2, I7). One check, one sentence, two callers.
///
/// A guard rather than a bare predicate (D-E): the refusal SENTENCE is the part
/// that must not be retyped (STD-001), and a `bool` would leave every caller to
/// restate it — which is the duplication EN-2 exists to prevent.
pub(crate) fn ensure_status_token(kind: RecordKind, state: &str) -> anyhow::Result<()> {
    let vocab = statuses(kind);
    anyhow::ensure!(
        vocab.contains(&state),
        "`{state}` is not a {} status (known: {})",
        kind.as_str(),
        vocab.join(", ")
    );
    Ok(())
}

/// The token a DEC-088 user acceptance unlocks. One spelling, one owner (STD-001).
const ACCEPTED_STATUS: &str = "accepted";

/// The status a **user acceptance** moves a record to, or `None` where the kind's
/// vocabulary has no such state (SL-233 DEC-088).
///
/// Derived from the kind's own vocabulary rather than invented per kind: a
/// hypothesis is `confirmed` by evidence and a question is `answered` by an
/// answer, and neither is a user *accepting* something as true. Only the decision
/// vocabulary carries `accepted`, so only a decision has anything for an
/// acceptance to unlock — and if another kind gains the token, this follows
/// without an edit.
pub(crate) fn accepted_status(k: RecordKind) -> Option<&'static str> {
    statuses(k).iter().copied().find(|s| *s == ACCEPTED_STATUS)
}

/// Statuses that make a record **unusable as an adoption target** (SL-233 EX-4):
/// withdrawn from the corpus rather than merely settled.
///
/// Distinct from both the hide-set and the terminal set, and the difference is
/// the point. An `answered` question or a `validated` assumption is settled and
/// hidden, and adopting one is exactly right — the inquiry it disposes has its
/// answer. A `superseded` decision is not an answer to anything; binding a design
/// inquiry to it records a resolution against a record the corpus has withdrawn.
const WITHDRAWN_STATUSES: &[&str] = &[
    "invalidated",
    "obsolete",
    "rejected",
    "superseded",
    "retracted",
    "retired",
    "waived",
    "refuted",
];

/// Whether `status` withdraws a record from use as an adoption target.
pub(crate) fn is_withdrawn(status: &str) -> bool {
    WITHDRAWN_STATUSES.contains(&status)
}

/// Resolve `reference` to a record that exists and is usable as an adoption
/// target (SL-233 EX-4) — the kind check and the status check, together, because
/// a ref that names a real kind but no record is the more likely mistake.
pub(crate) fn adoptable(root: &Path, reference: &str) -> anyhow::Result<(RecordKind, u32)> {
    let (kind, id) = resolve_ref(reference)?;
    let record = read_record(root, kind, id)
        .with_context(|| format!("`{reference}` names no record this project holds"))?;
    anyhow::ensure!(
        !is_withdrawn(&record.status),
        "`{reference}` is `{}` — a withdrawn record cannot be adopted as a design \
         disposition; adopt a live record or create one",
        record.status
    );
    Ok((kind, id))
}

/// Whether `status` is in the kind's default-list hide-set (a settled state). An
/// out-of-vocab token (impossible on a serde-validated item, but the predicate is
/// stringly) is treated as not-hidden. `--all` / explicit `--status` override in
/// `retain` (PHASE-03).
pub(crate) fn is_hidden(k: RecordKind, status: &str) -> bool {
    hidden(k).contains(&status)
}

/// The kind's hide-set — the private companion to `statuses`.
const fn hidden(k: RecordKind) -> &'static [&'static str] {
    match k {
        RecordKind::Assumption => ASSUMPTION_HIDDEN,
        RecordKind::Decision => DECISION_HIDDEN,
        RecordKind::Question => QUESTION_HIDDEN,
        RecordKind::Constraint => CONSTRAINT_HIDDEN,
        RecordKind::Evidence => EVIDENCE_HIDDEN,
        RecordKind::Hypothesis => HYPOTHESIS_HIDDEN,
        RecordKind::Concept => CONCEPT_HIDDEN,
    }
}

/// The kind's terminal set — the supersession guard (D2, SL-097 PHASE-01).
/// An already-terminal record is not status-flipped during supersession.
const fn terminal(k: RecordKind) -> &'static [&'static str] {
    match k {
        RecordKind::Assumption => ASSUMPTION_TERMINAL,
        RecordKind::Decision => DECISION_TERMINAL,
        RecordKind::Question => QUESTION_TERMINAL,
        RecordKind::Constraint => CONSTRAINT_TERMINAL,
        RecordKind::Evidence => EVIDENCE_TERMINAL,
        RecordKind::Hypothesis => HYPOTHESIS_TERMINAL,
        RecordKind::Concept => CONCEPT_TERMINAL,
    }
}

// ---------------------------------------------------------------------------
// Closed facet value-enums (kebab serde + an `as_str` render mirror + known-set)
// ---------------------------------------------------------------------------

/// An assumption's confidence level (assumption facet only). Closed set, kebab
/// serde; optional (the `"" -> None` seam — seeded empty until assessed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    /// The kebab string for render (matches the serde rename). Pure.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the show arms now render closed tokens through serde; as_str survives as \
                      the contract mirror that pins those tokens (EX-8) and as the cfg(test) \
                      TOML round-trip's emit"
        )
    )]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Confidence::Low => "low",
            Confidence::Medium => "medium",
            Confidence::High => "high",
        }
    }

    /// The known-set — the drift-canary authority (VT-3). Lockstep with the
    /// variants (`confidence_known_set_matches_variants`); read by that canary and
    /// by `facet_fields`, which takes its `Closed` tokens from here rather than
    /// retyping them (STD-001, SL-249 D4).
    pub(crate) const KNOWN: &'static [&'static str] = &["low", "medium", "high"];
}

/// How evidence was obtained. Closed set, kebab serde; optional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Provenance {
    Inspection,
    Experiment,
    Reproduction,
    Citation,
}

impl Provenance {
    /// The kebab string for render.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the show arms now render closed tokens through serde; as_str survives as \
                      the contract mirror that pins those tokens (EX-8) and as the cfg(test) \
                      TOML round-trip's emit"
        )
    )]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Provenance::Inspection => "inspection",
            Provenance::Experiment => "experiment",
            Provenance::Reproduction => "reproduction",
            Provenance::Citation => "citation",
        }
    }

    /// The known-set — the drift-canary authority (VT-3); also `facet_fields`'s
    /// `Closed` token source (STD-001, SL-249 D4).
    pub(crate) const KNOWN: &'static [&'static str] =
        &["inspection", "experiment", "reproduction", "citation"];
}

/// The basis an assumption rests on (assumption facet only). Closed set, kebab
/// serde; optional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Basis {
    Observation,
    PriorArt,
    DesignInference,
    ExternalSource,
    OperatorJudgement,
}

impl Basis {
    /// The kebab string for render (matches the serde rename). Pure.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the show arms now render closed tokens through serde; as_str survives as \
                      the contract mirror that pins those tokens (EX-8) and as the cfg(test) \
                      TOML round-trip's emit"
        )
    )]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Basis::Observation => "observation",
            Basis::PriorArt => "prior-art",
            Basis::DesignInference => "design-inference",
            Basis::ExternalSource => "external-source",
            Basis::OperatorJudgement => "operator-judgement",
        }
    }

    /// The known-set — the drift-canary authority (VT-3); also `facet_fields`'s
    /// `Closed` token source (STD-001, SL-249 D4).
    pub(crate) const KNOWN: &'static [&'static str] = &[
        "observation",
        "prior-art",
        "design-inference",
        "external-source",
        "operator-judgement",
    ];
}

/// Where a constraint originates (constraint facet only). Closed set, kebab serde;
/// optional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ConstraintSource {
    Canon,
    Adr,
    External,
    Technical,
    Legal,
    Compatibility,
    Operator,
}

impl ConstraintSource {
    /// The kebab string for render (matches the serde rename). Pure.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the show arms now render closed tokens through serde; as_str survives as \
                      the contract mirror that pins those tokens (EX-8) and as the cfg(test) \
                      TOML round-trip's emit"
        )
    )]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            ConstraintSource::Canon => "canon",
            ConstraintSource::Adr => "adr",
            ConstraintSource::External => "external",
            ConstraintSource::Technical => "technical",
            ConstraintSource::Legal => "legal",
            ConstraintSource::Compatibility => "compatibility",
            ConstraintSource::Operator => "operator",
        }
    }

    /// The known-set — the drift-canary authority (VT-3); also `facet_fields`'s
    /// `Closed` token source (STD-001, SL-249 D4).
    pub(crate) const KNOWN: &'static [&'static str] = &[
        "canon",
        "adr",
        "external",
        "technical",
        "legal",
        "compatibility",
        "operator",
    ];
}

// ---------------------------------------------------------------------------
// The validated entity + its typed facet enum-of-structs (L2)
// ---------------------------------------------------------------------------

/// The validated knowledge record (design §5). `id/slug/title/status` are top-level
/// in the toml so the file also round-trips into the shared `meta::Meta`.
/// `record_kind` is stored AND implied by the tree dir — stored so one read yields
/// the entity without path inspection. The `[facet]` is kind-dispatched; the
/// `[evidence]` is shared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KnowledgeRecord {
    id: u32,
    slug: String,
    title: String,
    record_kind: RecordKind,
    status: String,
    created: String,
    updated: String,
    tags: Vec<String>,
    facet: RecordFacet,
    evidence: Evidence,
    tier1: Vec<crate::relation::RelationEdge>,
    /// Prose body read from the sibling `record-NNN.md`.
    pub(crate) body: String,
}

// Each of the seven facet structs below derives `Serialize` for exactly one reader:
// `facet_serde_form`, which projects the typed facet's values through serde because
// Rust has no reflection over struct fields and DEC-169 refused a proc macro for it.
// Nothing else serialises them — the on-disk emit goes through `render_record_toml` /
// `toml_edit`. Consequently there are deliberately NO `rename` attributes: each
// struct's field names already equal its `facet_fields` row names character for
// character, and `each_kinds_typed_facet_serialises_exactly_its_table_row` is what
// keeps that true (a drifted name would silently project as `FacetValue::Absent`).

/// The typed facet, kind-dispatched (one variant per kind — no untyped bag). Built
/// by `validate` off the kind-blind `RawFacet` superset, so the wrong kind's fields
/// can never reach the wrong variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RecordFacet {
    Assumption(AssumptionFacet),
    Decision(DecisionFacet),
    Question(QuestionFacet),
    Constraint(ConstraintFacet),
    Evidence(EvidenceFacet),
    Hypothesis(HypothesisFacet),
    Concept(ConceptFacet),
}

/// The assumption facet — `confidence` is assumption-only (§9). Every optional
/// field is `""`/`[]` → absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct AssumptionFacet {
    claim: Option<String>,
    confidence: Option<Confidence>,
    basis: Option<Basis>,
    validation_plan: Option<String>,
    validated_by: Option<String>,
    validated_on: Option<String>,
    invalidated_by: Option<String>,
    invalidated_on: Option<String>,
}

/// The decision facet (§9). `alternatives`/`consequences` are lists; every `…_by`
/// is free-text attribution; `…_on` is an unvalidated ISO date string.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct DecisionFacet {
    context: Option<String>,
    choice: Option<String>,
    alternatives: Vec<String>,
    rationale: Option<String>,
    consequences: Vec<String>,
    decided_by: Option<String>,
    decided_on: Option<String>,
}

/// The question facet (§9).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct QuestionFacet {
    question: Option<String>,
    why_matters: Option<String>,
    answer: Option<String>,
    answered_by: Option<String>,
    answered_on: Option<String>,
}

/// The constraint facet (§9). `applies_to` is a list; `source` is the closed
/// `ConstraintSource` enum.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct ConstraintFacet {
    statement: Option<String>,
    source: Option<ConstraintSource>,
    applies_to: Vec<String>,
    waiver_reason: Option<String>,
    waived_by: Option<String>,
    waived_on: Option<String>,
}

/// The evidence facet — an observed datum with provenance and confidence.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct EvidenceFacet {
    pub(crate) datum: Option<String>,
    pub(crate) provenance: Option<Provenance>,
    pub(crate) confidence: Option<Confidence>,
}

/// The hypothesis facet — a testable proposition that predicts an outcome.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct HypothesisFacet {
    pub(crate) proposition: Option<String>,
    pub(crate) predicts: Option<String>,
}

/// The concept facet — currently empty (D2, unit struct). Every concept rides
/// its attributed prose body; the facet exists only to satisfy the kind-scaffold
/// contract (a `[facet]` header even when empty).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub(crate) struct ConceptFacet {}

/// The shared evidence block (all seven kinds, §9): free-text citations. Never the
/// queryable relation graph (D5) — three plain `Vec<String>`, `[]` default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Evidence {
    supports: Vec<String>,
    contradicts: Vec<String>,
    notes: Vec<String>,
}

// ---------------------------------------------------------------------------
// Three-layer tolerant parse (the entity-model parse tier — §5)
// ---------------------------------------------------------------------------

/// The tolerant top layer. `status` stays `String` (validated against
/// `statuses(kind)` at the CLI seam, PHASE-03 — not here). `[facet]` is read as ONE
/// kind-blind superset `RawFacet` (every field across all seven kinds, each
/// `#[serde(default)]`), so the read is kind-blind and `validate` is kind-aware.
/// `[evidence]` defaults empty.
#[derive(Debug, Deserialize)]
struct RawRecordToml {
    id: u32,
    slug: String,
    title: String,
    record_kind: RecordKind,
    status: String,
    created: String,
    updated: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    facet: RawFacet,
    #[serde(default)]
    evidence: RawEvidence,
}

/// The kind-blind facet superset (§5): every field of every kind's facet, all
/// `#[serde(default)]`, all raw `String`/`Vec<String>` (the `"" -> None` seam is a
/// `validate` pass, not a serde derive). `validate` reads only the fields its
/// `record_kind` owns and discards the rest.
/// `Serialize` is carried for one reader: `I2` derives this struct's key set
/// through serde rather than restating it, so a field added here without a
/// `facet_fields` row fails the suite (DEC-169's idiom). Nothing serialises a
/// `RawFacet` in production — the emit goes through `render_record_toml` /
/// `toml_edit`.
#[derive(Debug, Default, Deserialize, Serialize)]
struct RawFacet {
    // assumption
    #[serde(default)]
    claim: String,
    #[serde(default)]
    confidence: String,
    #[serde(default)]
    basis: String,
    #[serde(default)]
    validation_plan: String,
    #[serde(default)]
    validated_by: String,
    #[serde(default)]
    validated_on: String,
    #[serde(default)]
    invalidated_by: String,
    #[serde(default)]
    invalidated_on: String,
    // decision
    #[serde(default)]
    context: String,
    #[serde(default)]
    choice: String,
    #[serde(default)]
    alternatives: Vec<String>,
    #[serde(default)]
    rationale: String,
    #[serde(default)]
    consequences: Vec<String>,
    #[serde(default)]
    decided_by: String,
    #[serde(default)]
    decided_on: String,
    // question
    #[serde(default)]
    question: String,
    #[serde(default)]
    why_matters: String,
    #[serde(default)]
    answer: String,
    #[serde(default)]
    answered_by: String,
    #[serde(default)]
    answered_on: String,
    // constraint
    #[serde(default)]
    statement: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    applies_to: Vec<String>,
    #[serde(default)]
    waiver_reason: String,
    #[serde(default)]
    waived_by: String,
    #[serde(default)]
    waived_on: String,
    // evidence
    #[serde(default)]
    datum: String,
    #[serde(default)]
    provenance: String,
    // evidence confidence — re-uses the `confidence` field already declared
    // hypothesis
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    predicts: String,
}

/// The tolerant evidence layer — three free lists, `[]` default.
#[derive(Debug, Default, Deserialize)]
struct RawEvidence {
    #[serde(default)]
    supports: Vec<String>,
    #[serde(default)]
    contradicts: Vec<String>,
    #[serde(default)]
    notes: Vec<String>,
}

/// Parse a kebab token into its closed enum via the serde derive — the single
/// source of the variant↔string mapping (the `as_str` mirrors render only). Mirrors
/// `backlog::parse_enum`.
fn parse_enum<T: serde::de::DeserializeOwned>(token: &str, what: &str) -> anyhow::Result<T> {
    use serde::de::IntoDeserializer;
    let de: serde::de::value::StrDeserializer<'_, serde::de::value::Error> =
        token.into_deserializer();
    T::deserialize(de).map_err(|e| anyhow::anyhow!("invalid {what} `{token}`: {e}"))
}

/// The `"" -> None` seam for an optional closed enum: an empty token is absent; a
/// non-empty token parses to its variant (erroring on an unknown one).
fn optional_enum<T: serde::de::DeserializeOwned>(
    token: &str,
    what: &str,
) -> anyhow::Result<Option<T>> {
    if token.is_empty() {
        Ok(None)
    } else {
        parse_enum(token, what).map(Some)
    }
}

/// The `"" -> None` seam for an optional free-text field. Consumes the raw string.
fn optional_text(text: String) -> Option<String> {
    if text.is_empty() { None } else { Some(text) }
}

/// Validate a tolerant `RawRecordToml` into a typed [`KnowledgeRecord`] — the second
/// layer of the parse model. Dispatches the kind-blind `RawFacet` on `record_kind`
/// to the right typed [`RecordFacet`] variant, mapping every seeded `""`/`[]` to
/// absent, and validates the closed facet enums. Consumes the raw layer.
fn validate(raw: RawRecordToml) -> anyhow::Result<KnowledgeRecord> {
    let facet = validate_facet(raw.record_kind, raw.facet)?;
    let evidence = Evidence {
        supports: raw.evidence.supports,
        contradicts: raw.evidence.contradicts,
        notes: raw.evidence.notes,
    };
    Ok(KnowledgeRecord {
        id: raw.id,
        slug: raw.slug,
        title: raw.title,
        record_kind: raw.record_kind,
        status: raw.status,
        created: raw.created,
        updated: raw.updated,
        tags: raw.tags,
        facet,
        evidence,
        tier1: Vec::new(),
        // Filled by `read_record` from the sibling .md; empty otherwise.
        body: String::new(),
    })
}

/// Dispatch the kind-blind `RawFacet` on `record_kind` to the typed variant — the
/// kind-aware half of "kind-blind read, kind-aware validate" (§5). Each arm reads
/// only the fields its kind owns through the `"" -> None` / `[]`-passthrough seams.
fn validate_facet(kind: RecordKind, raw: RawFacet) -> anyhow::Result<RecordFacet> {
    Ok(match kind {
        RecordKind::Assumption => RecordFacet::Assumption(AssumptionFacet {
            claim: optional_text(raw.claim),
            confidence: optional_enum(&raw.confidence, "confidence")?,
            basis: optional_enum(&raw.basis, "basis")?,
            validation_plan: optional_text(raw.validation_plan),
            validated_by: optional_text(raw.validated_by),
            validated_on: optional_text(raw.validated_on),
            invalidated_by: optional_text(raw.invalidated_by),
            invalidated_on: optional_text(raw.invalidated_on),
        }),
        RecordKind::Decision => RecordFacet::Decision(DecisionFacet {
            context: optional_text(raw.context),
            choice: optional_text(raw.choice),
            alternatives: raw.alternatives,
            rationale: optional_text(raw.rationale),
            consequences: raw.consequences,
            decided_by: optional_text(raw.decided_by),
            decided_on: optional_text(raw.decided_on),
        }),
        RecordKind::Question => RecordFacet::Question(QuestionFacet {
            question: optional_text(raw.question),
            why_matters: optional_text(raw.why_matters),
            answer: optional_text(raw.answer),
            answered_by: optional_text(raw.answered_by),
            answered_on: optional_text(raw.answered_on),
        }),
        RecordKind::Constraint => RecordFacet::Constraint(ConstraintFacet {
            statement: optional_text(raw.statement),
            source: optional_enum(&raw.source, "source")?,
            applies_to: raw.applies_to,
            waiver_reason: optional_text(raw.waiver_reason),
            waived_by: optional_text(raw.waived_by),
            waived_on: optional_text(raw.waived_on),
        }),
        RecordKind::Evidence => RecordFacet::Evidence(EvidenceFacet {
            datum: optional_text(raw.datum),
            provenance: optional_enum(&raw.provenance, "provenance")?,
            confidence: optional_enum(&raw.confidence, "confidence")?,
        }),
        RecordKind::Hypothesis => RecordFacet::Hypothesis(HypothesisFacet {
            proposition: optional_text(raw.proposition),
            predicts: optional_text(raw.predicts),
        }),
        RecordKind::Concept => {
            let _ = raw;
            RecordFacet::Concept(ConceptFacet::default())
        }
    })
}

// ---------------------------------------------------------------------------
// The per-kind facet field table (SL-249 §5.1) — the single authored derivation
//
// Four consumers share it: `knowledge edit <kind>`'s flag set, `knowledge
// settle`'s settleable states (DEC-178), `doctor`'s inert-key tripwire
// (DEC-177), and the step-5 write's shape dispatch. It sits beside
// `validate_facet` because it is the data form of what that function's arms
// already say in code, and splitting them across modules is how the two drift.
//
// Authoring is forced — Rust has no reflection over struct fields and DEC-169
// refused a proc macro written for one table — so the design question is only
// how it is kept honest. Three pins in `mod tests`, each one comparison:
//
// - `I2` totality: the union over `RecordKind::ALL` equals `RawFacet`'s serde
//   key set. A model field with no row fails; a row naming no field fails too.
// - `I3` placement, as an EQUALITY: the fields `validate_facet` retains for a
//   kind equal that kind's row. Inclusion is blind to a row handed a field its
//   kind does not own (RV-349 F-3 round one).
// - `I3b` uniqueness: no row names a field twice — the case both set
//   comparisons collapse silently (F-3 round two).
//
// What no pin can see: the row ORDER (EX-1's "template order"), which only the
// template pin (`VT-2`, R5) reads, and then only as a set. Order is a reading
// convenience, not an enforced invariant.
// ---------------------------------------------------------------------------

/// Which tier a facet field belongs to (DEC-150). `Deciding` is the minimum set a
/// reader needs to act on the record; `Argument` is the supporting material that
/// justifies it — the bulk (DEC-080 measures a decision facet at ~4.5 KB against a
/// 274-byte prose body, almost all of it `alternatives`/`consequences`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tier {
    Deciding,
    Argument,
}

/// Which tiers a render keeps. `All` is NOT `Deciding` and `Argument` spelled
/// twice — it is the existing whole-facet render, and `knowledge show` passes it to
/// stay byte-identical. Neither renderer takes an empty-state argument alongside
/// this one (D6): a filter that keeps nothing renders nothing, and the marker that
/// stands in its place is composed one layer up, where the record reference and the
/// root are in hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TierFilter {
    All,
    Only(Tier),
}

impl TierFilter {
    /// Whether a field of `tier` survives this filter.
    fn keeps(self, tier: Tier) -> bool {
        match self {
            TierFilter::All => true,
            TierFilter::Only(only) => only == tier,
        }
    }
}

// STD-001: the three names ("skip"/"facets"/"full") have one definition — this enum's
// `as_str`. PHASE-04 makes this a `clap::ValueEnum`; the value names must come from
// here, never from a second literal list.
/// How much of each inbound knowledge record a composed read carries (SL-246
/// design). `Default = Skip` is C1 expressed in the type: adding the level changes
/// nothing by itself, so no call site has to remember the safe default and no later
/// caller can accidentally default to a level that reads the corpus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum KnowledgeLevel {
    /// No knowledge block. Byte-identical to the pre-SL-246 surface.
    #[default]
    Skip,
    /// Per record: the fields that say what rules, and what would change whether
    /// the ruling still stands (DEC-150). Never *renders* the `.md` prose body —
    /// but it does still READ it, because `read_record` loads the body
    /// unconditionally. `C7`'s facet-only read path is NOT delivered by SL-246;
    /// it is deferred to `CHR-074` (RV-372 `F-3`). Do not rely on this level to
    /// avoid the I/O.
    Facets,
    /// The complete record, prose body included.
    Full,
}

impl KnowledgeLevel {
    /// Every variant, in declaration order — the single enumeration `FromStr`'s
    /// error message and `ALL`-driven callers derive from (STD-001: one definition
    /// of the three names, never a second literal list).
    pub(crate) const ALL: [KnowledgeLevel; 3] = [
        KnowledgeLevel::Skip,
        KnowledgeLevel::Facets,
        KnowledgeLevel::Full,
    ];

    /// The lowercase CLI token for this level — `skip` / `facets` / `full`. The
    /// exhaustive match (no wildcard arm) makes a future fourth variant a compile
    /// error here, not a silent gap.
    ///
    /// A method is its own dead-code unit distinct from the enum it is defined on
    /// (the enum's `expect(dead_code)` does not cover it) — PHASE-04 wires the
    /// first non-test caller.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            KnowledgeLevel::Skip => "skip",
            KnowledgeLevel::Facets => "facets",
            KnowledgeLevel::Full => "full",
        }
    }
}

impl std::str::FromStr for KnowledgeLevel {
    type Err = anyhow::Error;

    /// Finds by [`KnowledgeLevel::as_str`] over [`KnowledgeLevel::ALL`] — never a
    /// second `match` spelling the three names (STD-001, the orchestrator's
    /// ruling). The error message is derived from the same `ALL` so a fourth
    /// variant cannot desync it.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        KnowledgeLevel::ALL
            .into_iter()
            .find(|level| level.as_str() == s)
            .ok_or_else(|| {
                let names: Vec<&str> = KnowledgeLevel::ALL.map(KnowledgeLevel::as_str).to_vec();
                anyhow::anyhow!(
                    "unknown knowledge level `{s}` (expected one of: {})",
                    names.join(", ")
                )
            })
    }
}

impl std::fmt::Display for KnowledgeLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One facet field: its key, the shape a writer must emit for it, and the tier it
/// belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FacetFieldRow {
    pub(crate) name: &'static str,
    /// What the field holds, in one line — the single source for both the
    /// `knowledge edit` flag help ([`with_facet_help`]) and `doctrine vocabulary`.
    pub(crate) meaning: &'static str,
    /// Read by the pins (which derive each field's test value from it) and by
    /// PHASE-04's `toml_edit` write dispatch.
    pub(crate) shape: FieldShape,
    /// DEC-150's ruling for this field, pinned by
    /// `the_deciding_tier_matches_dec_150s_per_kind_ruling`.
    ///
    /// **Do not give `FacetFieldRow` a `Default` impl, a `tier` fallback, or write
    /// `..Default::default()` in a row literal.** The drift canary
    /// `the_facet_table_union_holds_exactly_raw_facets_serde_keys` forces a new
    /// facet field to gain a row, and a mandatory field on a plain struct literal
    /// then forces that row to name a tier — a compile error. Any default turns
    /// that compile error into a silent mis-tiering.
    pub(crate) tier: Tier,
}

/// The emit shape of a facet field — free text, a list of strings, or one token
/// from a closed set. `Closed` carries the enum's own `KNOWN` set rather than a
/// retyped literal (STD-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldShape {
    Text,
    /// A calendar date, `YYYY-MM-DD`.
    Date,
    List,
    Closed(&'static [&'static str]),
}

const ASSUMPTION_FACET_FIELDS: &[FacetFieldRow] = &[
    FacetFieldRow {
        name: "claim",
        meaning: "What is being assumed.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "confidence",
        meaning: "How sure.",
        shape: FieldShape::Closed(Confidence::KNOWN),
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "basis",
        meaning: "What the assumption rests on.",
        shape: FieldShape::Closed(Basis::KNOWN),
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "validation_plan",
        meaning: "How the assumption would be validated.",
        shape: FieldShape::Text,
        tier: Tier::Argument,
    },
    FacetFieldRow {
        name: "validated_by",
        meaning: "Who validated it.",
        shape: FieldShape::Text,
        tier: Tier::Argument,
    },
    FacetFieldRow {
        name: "validated_on",
        meaning: "When it was validated.",
        shape: FieldShape::Date,
        tier: Tier::Argument,
    },
    FacetFieldRow {
        name: "invalidated_by",
        meaning: "Who invalidated it.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "invalidated_on",
        meaning: "When it was invalidated.",
        shape: FieldShape::Date,
        tier: Tier::Argument,
    },
];

const DECISION_FACET_FIELDS: &[FacetFieldRow] = &[
    FacetFieldRow {
        name: "context",
        meaning: "The situation the decision was taken in.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "choice",
        meaning: "What was chosen.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "alternatives",
        meaning: "What else was considered.",
        shape: FieldShape::List,
        tier: Tier::Argument,
    },
    FacetFieldRow {
        name: "rationale",
        meaning: "Why this choice over the alternatives.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "consequences",
        meaning: "What the choice commits us to.",
        shape: FieldShape::List,
        tier: Tier::Argument,
    },
    FacetFieldRow {
        name: "decided_by",
        meaning: "Who decided.",
        shape: FieldShape::Text,
        tier: Tier::Argument,
    },
    FacetFieldRow {
        name: "decided_on",
        meaning: "When it was decided.",
        shape: FieldShape::Date,
        tier: Tier::Argument,
    },
];

const QUESTION_FACET_FIELDS: &[FacetFieldRow] = &[
    FacetFieldRow {
        name: "question",
        meaning: "The question itself.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "why_matters",
        meaning: "What turns on the answer.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "answer",
        meaning: "The answer, once there is one.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "answered_by",
        meaning: "Who answered it.",
        shape: FieldShape::Text,
        tier: Tier::Argument,
    },
    FacetFieldRow {
        name: "answered_on",
        meaning: "When it was answered.",
        shape: FieldShape::Date,
        tier: Tier::Argument,
    },
];

const CONSTRAINT_FACET_FIELDS: &[FacetFieldRow] = &[
    FacetFieldRow {
        name: "statement",
        meaning: "What the constraint requires or forbids.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "source",
        meaning: "Where the constraint comes from.",
        shape: FieldShape::Closed(ConstraintSource::KNOWN),
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "applies_to",
        meaning: "What it binds.",
        shape: FieldShape::List,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "waiver_reason",
        meaning: "Why it was waived.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "waived_by",
        meaning: "Who waived it.",
        shape: FieldShape::Text,
        tier: Tier::Argument,
    },
    FacetFieldRow {
        name: "waived_on",
        meaning: "When it was waived.",
        shape: FieldShape::Date,
        tier: Tier::Argument,
    },
];

const EVIDENCE_FACET_FIELDS: &[FacetFieldRow] = &[
    FacetFieldRow {
        name: "datum",
        meaning: "What was observed.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "provenance",
        meaning: "How the datum was obtained.",
        shape: FieldShape::Closed(Provenance::KNOWN),
        tier: Tier::Deciding,
    },
    // Legitimately shared with the assumption row — multiplicity ACROSS rows is
    // sound (§5.5 "The one shared field name"); only within a row is it damage.
    FacetFieldRow {
        name: "confidence",
        meaning: "How sure.",
        shape: FieldShape::Closed(Confidence::KNOWN),
        tier: Tier::Deciding,
    },
];

const HYPOTHESIS_FACET_FIELDS: &[FacetFieldRow] = &[
    FacetFieldRow {
        name: "proposition",
        meaning: "The proposition under test.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
    FacetFieldRow {
        name: "predicts",
        meaning: "What it predicts we would observe.",
        shape: FieldShape::Text,
        tier: Tier::Deciding,
    },
];

/// Concept's `[facet]` is empty by design (DEC-172/DEC-173) — its content is its
/// prose. The empty row is a case, not an exception: `I3` confirms it retains
/// nothing, and `VT-2` confirms the template's bare `[facet]` header matches.
const CONCEPT_FACET_FIELDS: &[FacetFieldRow] = &[];

/// Every field one record kind owns, in template order — the single authored
/// derivation of the per-kind field sets (STD-001).
pub(crate) const fn facet_fields(kind: RecordKind) -> &'static [FacetFieldRow] {
    match kind {
        RecordKind::Assumption => ASSUMPTION_FACET_FIELDS,
        RecordKind::Decision => DECISION_FACET_FIELDS,
        RecordKind::Question => QUESTION_FACET_FIELDS,
        RecordKind::Constraint => CONSTRAINT_FACET_FIELDS,
        RecordKind::Evidence => EVIDENCE_FACET_FIELDS,
        RecordKind::Hypothesis => HYPOTHESIS_FACET_FIELDS,
        RecordKind::Concept => CONCEPT_FACET_FIELDS,
    }
}

/// One facet field with its value, in template order — what a renderer consumes.
struct FacetField {
    key: &'static str,
    /// The row's tier, carried through so a caller that asked for `All` can still
    /// tell the two tiers apart.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "EX-3 admits the tier on the projected field now; the Facets level reads it"
        )
    )]
    tier: Tier,
    value: FacetValue,
}

/// A facet field's value as the renderers need it.
///
/// `Absent` means a **null text/closed field only**. An empty list stays
/// `List(vec![])`, and that distinction is load-bearing: `knowledge show` renders
/// absence asymmetrically across its two arms and must keep doing so. The text arm
/// conceals (`Absent` and `List(vec![])` both emit nothing); the JSON arm emits
/// every field of the filtered set, `Absent` as `null` and `List(vec![])` as `[]`.
/// Collapsing an empty list into `Absent` would move `[]` to `null` on the JSON arm.
enum FacetValue {
    Text(String),
    List(Vec<String>),
    Absent,
}

impl FacetValue {
    /// Whether this value carries nothing a reader could act on — `Absent`, or a
    /// list with no items. The ONE definition of "blank" (STD-001, SL-246 `EX-2` as
    /// amended), consumed by `facet_state` and therefore by BOTH render arms, so
    /// they cannot disagree about which empty state a record is in.
    ///
    /// Deliberately NOT a change to what `FacetValue` MEANS or to how either leaf
    /// renderer projects it: `List(vec![])` still serialises as `[]` on the JSON
    /// arm and still renders nothing on the text arm (PHASE-01 `EX-7`). The
    /// widening is needed because facet list rows are bare `Vec<String>`, never
    /// `Option<Vec<String>>` (`DecisionFacet::alternatives`, `::consequences`,
    /// `ConstraintFacet::applies_to`), and every shipped template seeds them
    /// empty — so an unfilled record's lists arrive as `List(vec![])` and an
    /// `Absent`-only test would miss an unfilled `CON` at either level and an
    /// unfilled `DEC` at `full`.
    fn is_blank(&self) -> bool {
        match self {
            FacetValue::Absent => true,
            FacetValue::List(items) => items.is_empty(),
            FacetValue::Text(_) => false,
        }
    }
}

/// The typed facet as its serde form, with the kind that owns it.
///
/// The **only** per-kind dispatch the value projection performs, and it names
/// variants, never fields — so the authored table stays the single enumeration of
/// per-kind field names (C4). `RecordFacet` carries no `kind()` helper; this
/// dispatch is where the kind comes from.
///
/// DEC-169's read-through-serde idiom, third application in this file (the others
/// are `Declaration::WIRE_KEYS` and the `RawFacet` union canary): Rust has no
/// reflection over struct fields, so the derive is the reader. Each facet struct's
/// field names already equal its row names exactly — no `rename` attributes — and
/// `each_kinds_typed_facet_serialises_exactly_its_table_row` is what holds that
/// true, since a drifted field name would otherwise silently read as `Absent`.
fn facet_serde_form(facet: &RecordFacet) -> (RecordKind, serde_json::Value) {
    fn form<T: Serialize>(kind: RecordKind, facet: &T) -> (RecordKind, serde_json::Value) {
        // Infallible for these types (no custom `Serialize`, no non-string map
        // keys, no floats) and unreachable in practice; `unwrap_used` /
        // `expect_used` / `panic` are denied, so the total branch yields `Null`,
        // which the caller reads as "no fields" rather than dropping any.
        (
            kind,
            serde_json::to_value(facet).unwrap_or(serde_json::Value::Null),
        )
    }
    match facet {
        RecordFacet::Assumption(f) => form(RecordKind::Assumption, f),
        RecordFacet::Decision(f) => form(RecordKind::Decision, f),
        RecordFacet::Question(f) => form(RecordKind::Question, f),
        RecordFacet::Constraint(f) => form(RecordKind::Constraint, f),
        RecordFacet::Evidence(f) => form(RecordKind::Evidence, f),
        RecordFacet::Hypothesis(f) => form(RecordKind::Hypothesis, f),
        RecordFacet::Concept(f) => form(RecordKind::Concept, f),
    }
}

/// The values of a facet's fields, in the authored table's order, filtered to
/// `tier` — the single projection both `show` arms render from.
///
/// **Not** named `facet_fields` (DEC-262): that name belongs to the authored table
/// this reads, which keeps its name, its signature and its `const fn`-ness. This is
/// "the values of the facet fields"; that is "the facet fields".
///
/// Each row's `name` is looked up in the serde form and its JSON value interpreted
/// through the row's declared `FieldShape`, so the shape column is load-bearing
/// here too. The closed enums need no special case: all four derive
/// `#[serde(rename_all = "kebab-case")]` and each one's `as_str` returns exactly
/// that token (`every_closed_enums_serde_token_equals_its_as_str` pins it), so
/// `Option<Confidence>` serialises to precisely what `map(Confidence::as_str)`
/// rendered before.
///
/// Totality without panics: a failed serialisation or a non-object form yields no
/// fields at all, making every field `Absent`. That is not an STD-003 silent skip —
/// the branch is unreachable once
/// `each_kinds_typed_facet_serialises_exactly_its_table_row` is green, and its only
/// observable consequence is an empty render, never a field quietly dropped from a
/// render that claims to be complete.
fn facet_field_values(facet: &RecordFacet, tier: TierFilter) -> Vec<FacetField> {
    let (kind, serialised) = facet_serde_form(facet);
    let empty = serde_json::Map::new();
    let fields = serialised.as_object().unwrap_or(&empty);

    facet_fields(kind)
        .iter()
        .filter(|row| tier.keeps(row.tier))
        .map(|row| FacetField {
            key: row.name,
            tier: row.tier,
            value: match (row.shape, fields.get(row.name)) {
                (FieldShape::List, Some(serde_json::Value::Array(items))) => FacetValue::List(
                    items
                        .iter()
                        .map(|item| item.as_str().unwrap_or_default().to_owned())
                        .collect(),
                ),
                (
                    FieldShape::Text | FieldShape::Date | FieldShape::Closed(_),
                    Some(serde_json::Value::String(text)),
                ) => FacetValue::Text(text.clone()),
                _ => FacetValue::Absent,
            },
        })
        .collect()
}

// ---------------------------------------------------------------------------
// The settleable transitions (SL-249 §5.2, DEC-178) — a derived SET, and a
// pinned annotation that may add detail to it but not extend it.
// ---------------------------------------------------------------------------

/// A resolving transition: its state, and the field whose content the
/// transition exists to capture. The actor/date pair is NOT here — it is
/// derived from the state token (DEC-178).
pub(crate) struct Settlement {
    pub(crate) state: &'static str,
    /// `None` where the kind's facet carries no post-hoc text field for the
    /// transition — an assumption records who validated it and when, and
    /// nothing else.
    pub(crate) captures: Option<&'static str>,
}

/// The suffixes that make a state settleable. A kind's facet must carry BOTH,
/// spelled from the state token — `answered` needs `answered_by` and
/// `answered_on`. One derivation, no retyped names (STD-001).
const SETTLEMENT_ACTOR_SUFFIX: &str = "_by";
const SETTLEMENT_DATE_SUFFIX: &str = "_on";

const ASSUMPTION_SETTLEMENTS: &[Settlement] = &[
    Settlement {
        state: "validated",
        captures: None,
    },
    Settlement {
        state: "invalidated",
        captures: None,
    },
];
const QUESTION_SETTLEMENTS: &[Settlement] = &[Settlement {
    state: "answered",
    captures: Some("answer"),
}];
const CONSTRAINT_SETTLEMENTS: &[Settlement] = &[Settlement {
    state: "waived",
    captures: Some("waiver_reason"),
}];
/// `DEC`, `EVD`, `HYP` and `CPT` settle nothing, and the empty row is the case
/// that makes `I5` hold by SHAPE: `accepted` is not guarded out of `settle`, it
/// was never in the derived set to begin with (DEC-088).
const NO_SETTLEMENTS: &[Settlement] = &[];

/// Which resolving transitions a kind has, and what each captures — the one
/// authored thing about settling. Its state set is pinned EQUAL to
/// [`derived_settleable`] (EX-2), so this table cannot quietly widen `settle`'s
/// reach; it only says which field holds the outcome, which no naming rule
/// derives (§5.2).
pub(crate) fn settlements(kind: RecordKind) -> &'static [Settlement] {
    match kind {
        RecordKind::Assumption => ASSUMPTION_SETTLEMENTS,
        RecordKind::Question => QUESTION_SETTLEMENTS,
        RecordKind::Constraint => CONSTRAINT_SETTLEMENTS,
        RecordKind::Decision
        | RecordKind::Evidence
        | RecordKind::Hypothesis
        | RecordKind::Concept => NO_SETTLEMENTS,
    }
}

/// The states of `kind` a settle may reach: a status token of this kind whose
/// facet carries both `<state>_by` and `<state>_on`.
///
/// Quantified over the STATUS VOCABULARY, intersected with the facet row (D-A) —
/// not a scan of facet field names. The distinction is load-bearing and both
/// legs do real work on the decision kind: `accepted` is a status but has no
/// `accepted_by`, and `decided_by`/`decided_on` are facet fields but `decided`
/// is no status of a decision. A facet-name scan would yield `decided` and give
/// `settle` a transition to a state the vocabulary does not hold. This is the
/// intersection `DEC-178`'s rationale describes as *"laying the status
/// vocabularies against the facet field names"*.
fn derived_settleable(kind: RecordKind) -> Vec<&'static str> {
    let owned: BTreeSet<&str> = facet_fields(kind).iter().map(|row| row.name).collect();
    statuses(kind)
        .iter()
        .copied()
        .filter(|state| {
            owned.contains(format!("{state}{SETTLEMENT_ACTOR_SUFFIX}").as_str())
                && owned.contains(format!("{state}{SETTLEMENT_DATE_SUFFIX}").as_str())
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Pure: plan a facet edit (SL-249 PHASE-04)
//
// The kind-aware half of the WRITE path, and the mirror of `validate_facet` on
// the read path. Every decision an edit needs — does this kind own the field,
// is the value's shape the row's shape, is a closed token one the enum knows —
// is made here, against `facet_fields`'s row, with no filesystem in sight.
//
// `plan_facet_edits` is the SOLE constructor of a `FacetEdit`: its fields are
// private to this module, so "a validated edit" is a property of the type and
// not a convention a caller may forget (I4's facet half).
// ---------------------------------------------------------------------------

/// One caller-supplied edit, before it has been checked against any row — the
/// CLI's `--rationale x` or PHASE-06's `facet` map entry, verbatim.
pub(crate) struct RawEdit<'a> {
    pub(crate) field: &'a str,
    pub(crate) value: RawValue,
}

/// The two value shapes a caller can supply. `Text("")` is the clear for a
/// `Text` or `Closed` field; `List(vec![])` is the clear for a `List` one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RawValue {
    Text(String),
    List(Vec<String>),
}

/// A validated edit: a row this kind really owns, paired with a value of that
/// row's shape. Constructible only by [`plan_facet_edits`] — the fields stay
/// private to the module so the guarantee cannot be bypassed.
#[derive(Debug, Clone)]
pub(crate) struct FacetEdit {
    field: &'static FacetFieldRow,
    value: RawValue,
}

const EXPECTED_LIST: &str = "a list of values";
const EXPECTED_SINGLE: &str = "a single value";

/// Why [`plan_facet_edits`] refused. Typed rather than stringly so PHASE-06's
/// `CreateRecord.facet` map — which validates through this same function — can
/// discriminate without matching on prose (design D5). Converted to `anyhow` at
/// the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FacetEditRefusal {
    /// The kind owns no such field. Reachable from a map-shaped caller; the CLI
    /// surface catches it earlier, in clap.
    UnknownField { field: String, kind: RecordKind },
    /// A `Closed` field was given a token its own enum does not know.
    BadToken {
        field: String,
        value: String,
        known: &'static [&'static str],
    },
    /// A `Date` field was given something other than a calendar date.
    BadDate { field: String, value: String },
    /// A list where the row wants a single value, or the reverse. Unreachable
    /// from clap (a `Text` flag cannot receive a list) but reachable from the
    /// map-shaped caller.
    ShapeMismatch {
        field: String,
        expected: &'static str,
    },
}

impl std::fmt::Display for FacetEditRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            FacetEditRefusal::UnknownField { ref field, kind } => {
                let known = facet_fields(kind)
                    .iter()
                    .map(|row| row.name)
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(
                    f,
                    "`{field}` is not a facet field of a {} record",
                    kind.as_str()
                )?;
                if known.is_empty() {
                    write!(f, " — it carries none")
                } else {
                    write!(f, " — known fields: {known}")
                }
            }
            FacetEditRefusal::BadToken {
                ref field,
                ref value,
                known,
            } => write!(
                f,
                "`{field}`: `{value}` is not a known token — expected one of: {}",
                known.join(", ")
            ),
            FacetEditRefusal::BadDate {
                ref field,
                ref value,
            } => write!(
                f,
                "`{field}`: `{value}` is not a date — expected YYYY-MM-DD"
            ),
            FacetEditRefusal::ShapeMismatch {
                ref field,
                expected,
            } => write!(f, "`{field}` takes {expected}"),
        }
    }
}

/// Resolve each caller-supplied edit against `kind`'s row, in the caller's
/// order. The sole constructor of [`FacetEdit`].
///
/// An empty value is ALWAYS the clear and bypasses `Closed` token validation
/// (D6): `optional_enum` maps `""` to `None` before parsing it, so `""` is the
/// read model's own cleared form for a closed field. Validating it against
/// `KNOWN` would leave closed fields the one kind of field that cannot be
/// cleared.
pub(crate) fn plan_facet_edits(
    kind: RecordKind,
    given: &[RawEdit<'_>],
) -> Result<Vec<FacetEdit>, FacetEditRefusal> {
    given
        .iter()
        .map(|edit| {
            let field = facet_fields(kind)
                .iter()
                .find(|row| row.name == edit.field)
                .ok_or_else(|| FacetEditRefusal::UnknownField {
                    field: edit.field.to_string(),
                    kind,
                })?;
            check_shape(field, &edit.value)?;
            Ok(FacetEdit {
                field,
                value: edit.value.clone(),
            })
        })
        .collect()
}

/// The row's shape is the authority: a `List` row takes only a list, a `Text` or
/// `Closed` row only a single value, and a `Closed` row's token is checked
/// against that row's OWN `KNOWN` slice (never a retyped literal — STD-001).
fn check_shape(field: &FacetFieldRow, value: &RawValue) -> Result<(), FacetEditRefusal> {
    match (field.shape, value) {
        (FieldShape::List, RawValue::List(_)) | (FieldShape::Text, RawValue::Text(_)) => Ok(()),
        (FieldShape::Closed(known), RawValue::Text(token)) => {
            if token.is_empty() || known.contains(&token.as_str()) {
                Ok(())
            } else {
                Err(FacetEditRefusal::BadToken {
                    field: field.name.to_string(),
                    value: token.clone(),
                    known,
                })
            }
        }
        (FieldShape::Date, RawValue::Text(date)) => {
            if date.is_empty() || crate::clock::is_date(date) {
                Ok(())
            } else {
                Err(FacetEditRefusal::BadDate {
                    field: field.name.to_string(),
                    value: date.clone(),
                })
            }
        }
        (FieldShape::List, RawValue::Text(_)) => Err(FacetEditRefusal::ShapeMismatch {
            field: field.name.to_string(),
            expected: EXPECTED_LIST,
        }),
        (FieldShape::Text | FieldShape::Date | FieldShape::Closed(_), RawValue::List(_)) => {
            Err(FacetEditRefusal::ShapeMismatch {
                field: field.name.to_string(),
                expected: EXPECTED_SINGLE,
            })
        }
    }
}

/// The facet table's name on disk — one derivation for the writer's table
/// argument (STD-001).
const FACET_TABLE: &str = "facet";

/// Write a planned facet edit set to one record's `record-NNN.toml` — the thin
/// imperative shell over [`plan_facet_edits`]'s pure decisions (D3).
///
/// Rides `facet_write::apply_set_mixed` rather than opening a second envelope:
/// `edit_in_place` already gives read → parse → mutate → write-once-if-changed,
/// which is I11's idempotence and I7's inertness for free. A second envelope
/// would be the parallel implementation `AGENTS.md` forbids.
///
/// The posture is `RequirePresent` (F-1, DEC-170): all seven scaffolds seed
/// every facet key, so an absent one is damage and the refusal names `canonical`
/// rather than tail-inserting into the trailing `[relationships]`.
///
/// No `updated` stamp (D9): I4 reserves that to `dep_seq::apply_status`, and a
/// facet-only edit does not reach it.
pub(crate) fn apply_facet_edits(
    path: &Path,
    canonical: &str,
    edits: &[FacetEdit],
) -> anyhow::Result<bool> {
    crate::facet_write::apply_set_mixed(
        path,
        FACET_TABLE,
        &writer_fields(edits),
        crate::facet_write::KeyPosture::RequirePresent { record: canonical },
    )
}

/// Planned edits in the writer's own vocabulary — the ONE `FacetEdit` →
/// `facet_write::FacetField` derivation, shared by [`apply_facet_edits`] and
/// [`apply_settlement`]. Extracted rather than copied into the second caller
/// (`AGENTS.md`: no parallel implementation).
fn writer_fields(edits: &[FacetEdit]) -> Vec<crate::facet_write::FacetField> {
    edits
        .iter()
        .map(|edit| match edit.value {
            RawValue::Text(ref value) => crate::facet_write::FacetField::Str {
                key: edit.field.name,
                value: value.clone(),
            },
            RawValue::List(ref values) => crate::facet_write::FacetField::Arr {
                key: edit.field.name,
                values: values.clone(),
            },
        })
        .collect()
}

/// Apply planned facet edits and a status transition to one record in a single
/// edit-preserving write. Composes the two existing document-level cores over
/// one held document; introduces no third writer (`I4`, `RV-349` `F-2`).
///
/// `[facet]`, `status` and `updated` are keys of the SAME `record-NNN.toml`, so
/// there is no two-file transaction to order. Both cores mutate the held
/// document in memory only, and `edit_in_place` writes once — iff the closure
/// returns `Ok(true)`. A refusal from either leg propagates out of the closure
/// and nothing is written at all, so the partial settlement is removed rather
/// than mitigated.
///
/// Beyond the design's illustrative signature (§5.2) by two parameters, both
/// mechanically forced by the cores composed (D-C): `canonical` by
/// `KeyPosture::RequirePresent`'s F-1 refusal, `hint` by `apply_status`'s.
pub(crate) fn apply_settlement(
    path: &Path,
    canonical: &str,
    edits: &[FacetEdit],
    managed: &[(&str, &str)],
    hint: &str,
) -> anyhow::Result<bool> {
    let fields = writer_fields(edits);
    crate::facet_write::edit_in_place(path, |doc| {
        // Bound to locals, never `a()? || b()?`: `||` short-circuits, so a
        // changed facet leg would skip the status leg entirely and write a
        // green half-settlement — the exact defect this verb exists to remove.
        let facet_changed = crate::facet_write::set_facet_mixed(
            doc,
            FACET_TABLE,
            &fields,
            crate::facet_write::KeyPosture::RequirePresent { record: canonical },
        )?;
        let status_changed = crate::dep_seq::apply_status(doc, managed, hint)?;
        Ok(facet_changed || status_changed)
    })
}

// ---------------------------------------------------------------------------
// Pure: render (the byte-stable round-trip seam, the rec.rs hand-emit precedent)
//
// Test-only (`#[cfg(test)]`): this hand-emit backs VT-1's byte-stable round-trip
// proof and has no production caller — writes go through `render_record_toml_seed`
// (template) + `dep_seq::set_authored_status` (toml_edit). Gated per-fn, not by a blanket
// module suppression, so a future genuinely-dead symbol still trips the lint.
// ---------------------------------------------------------------------------

/// Render a populated [`KnowledgeRecord`] to its `record-NNN.toml` text — the
/// byte-stable round-trip seam (VT-1). Hand-emitted in the F1 on-disk order
/// (top-level meta → `[facet]` → `[evidence]`, NO `[[relation]]`/`[relationships]`),
/// every spliced value through `toml_string`/`toml_array_inner` so a hostile value
/// can neither break the document nor inject a key
/// (mem.pattern.render.toml-splice-escape-user-values). A naive `toml::to_string`
/// would bypass that seam and reorder keys, so the emit is by hand — the same idiom
/// as `rec::render_rec_toml_populated`.
#[cfg(test)]
fn render_record_toml(record: &KnowledgeRecord) -> String {
    [
        format!("schema = \"{SCHEMA_KNOWLEDGE}\"\nversion = 1\n\n"),
        format!("id = {}\n", record.id),
        format!("slug = {}\n", toml_string(&record.slug)),
        format!("title = {}\n", toml_string(&record.title)),
        format!("record_kind = \"{}\"\n", record.record_kind.as_str()),
        format!("status = {}\n", toml_string(&record.status)),
        format!("created = {}\n", toml_string(&record.created)),
        format!("updated = {}\n", toml_string(&record.updated)),
        format!("tags = [{}]\n", toml_array_inner(&record.tags)),
        render_facet(&record.facet),
        render_evidence(&record.evidence),
    ]
    .concat()
}

/// One `key = "value"` text line for an optional field — `""` when absent (the
/// inverse of the `"" -> None` parse seam, so a round-trip is byte-stable). The
/// value rides `toml_string` for escaping. Closed enums map through this too —
/// `kind.map(Enum::as_str)` yields the same `Option<&str>`.
#[cfg(test)]
fn opt_text_line(key: &str, value: Option<&str>) -> String {
    format!("{key} = {}\n", toml_string(value.unwrap_or("")))
}

/// One `key = [..]` list line, escaped through `toml_array_inner`.
#[cfg(test)]
fn list_line(key: &str, xs: &[String]) -> String {
    format!("{key} = [{}]\n", toml_array_inner(xs))
}

/// Render the `[facet]` block for the populated round-trip, kind-dispatched in the
/// template's field order so the emit is byte-stable against the on-disk layout.
#[cfg(test)]
fn render_facet(facet: &RecordFacet) -> String {
    let mut out = String::from("\n[facet]\n");
    match facet {
        RecordFacet::Assumption(f) => {
            out.push_str(&opt_text_line("claim", f.claim.as_deref()));
            out.push_str(&opt_text_line(
                "confidence",
                f.confidence.map(Confidence::as_str),
            ));
            out.push_str(&opt_text_line("basis", f.basis.map(Basis::as_str)));
            out.push_str(&opt_text_line(
                "validation_plan",
                f.validation_plan.as_deref(),
            ));
            out.push_str(&opt_text_line("validated_by", f.validated_by.as_deref()));
            out.push_str(&opt_text_line("validated_on", f.validated_on.as_deref()));
            out.push_str(&opt_text_line(
                "invalidated_by",
                f.invalidated_by.as_deref(),
            ));
            out.push_str(&opt_text_line(
                "invalidated_on",
                f.invalidated_on.as_deref(),
            ));
        }
        RecordFacet::Decision(f) => {
            out.push_str(&opt_text_line("context", f.context.as_deref()));
            out.push_str(&opt_text_line("choice", f.choice.as_deref()));
            out.push_str(&list_line("alternatives", &f.alternatives));
            out.push_str(&opt_text_line("rationale", f.rationale.as_deref()));
            out.push_str(&list_line("consequences", &f.consequences));
            out.push_str(&opt_text_line("decided_by", f.decided_by.as_deref()));
            out.push_str(&opt_text_line("decided_on", f.decided_on.as_deref()));
        }
        RecordFacet::Question(f) => {
            out.push_str(&opt_text_line("question", f.question.as_deref()));
            out.push_str(&opt_text_line("why_matters", f.why_matters.as_deref()));
            out.push_str(&opt_text_line("answer", f.answer.as_deref()));
            out.push_str(&opt_text_line("answered_by", f.answered_by.as_deref()));
            out.push_str(&opt_text_line("answered_on", f.answered_on.as_deref()));
        }
        RecordFacet::Constraint(f) => {
            out.push_str(&opt_text_line("statement", f.statement.as_deref()));
            out.push_str(&opt_text_line(
                "source",
                f.source.map(ConstraintSource::as_str),
            ));
            out.push_str(&list_line("applies_to", &f.applies_to));
            out.push_str(&opt_text_line("waiver_reason", f.waiver_reason.as_deref()));
            out.push_str(&opt_text_line("waived_by", f.waived_by.as_deref()));
            out.push_str(&opt_text_line("waived_on", f.waived_on.as_deref()));
        }
        RecordFacet::Evidence(f) => {
            out.push_str(&opt_text_line("datum", f.datum.as_deref()));
            out.push_str(&opt_text_line(
                "provenance",
                f.provenance.map(Provenance::as_str),
            ));
            out.push_str(&opt_text_line(
                "confidence",
                f.confidence.map(Confidence::as_str),
            ));
        }
        RecordFacet::Hypothesis(f) => {
            out.push_str(&opt_text_line("proposition", f.proposition.as_deref()));
            out.push_str(&opt_text_line("predicts", f.predicts.as_deref()));
        }
        RecordFacet::Concept(_) => {}
    }
    out
}

/// Render the shared `[evidence]` block for the populated round-trip.
#[cfg(test)]
fn render_evidence(e: &Evidence) -> String {
    [
        String::from("\n[evidence]\n"),
        list_line("supports", &e.supports),
        list_line("contradicts", &e.contradicts),
        list_line("notes", &e.notes),
    ]
    .concat()
}

// ---------------------------------------------------------------------------
// Pure: scaffold (the seed-empty materialiser — the backlog precedent)
// ---------------------------------------------------------------------------

/// Render `record-<id>.toml` from the kind's embedded template by token
/// substitution — the seeded-empty capture form (every facet/evidence field empty,
/// `status` == `default_status(kind)` baked into the template literal). The
/// `id/slug/title/status` keys round-trip into `meta::Meta`; `{{kind}}` is implied
/// by the template (one per kind), not a token.
fn render_record_toml_seed(
    kind: RecordKind,
    id: u32,
    slug: &str,
    title: &str,
    date: &str,
) -> anyhow::Result<String> {
    let template = match kind {
        RecordKind::Assumption => "templates/knowledge-assumption.toml",
        RecordKind::Decision => "templates/knowledge-decision.toml",
        RecordKind::Question => "templates/knowledge-question.toml",
        RecordKind::Constraint => "templates/knowledge-constraint.toml",
        RecordKind::Evidence => "templates/knowledge-evidence.toml",
        RecordKind::Hypothesis => "templates/knowledge-hypothesis.toml",
        RecordKind::Concept => "templates/knowledge-concept.toml",
    };
    Ok(crate::install::asset_text(template)?
        .replace("{{id}}", &id.to_string())
        .replace("{{slug}}", &toml_string(slug))
        .replace("{{title}}", &toml_string(title))
        .replace("{{date}}", date))
}

/// Render `record-<id>.md` from the embedded prose template: `{{ref}}` (the
/// canonical id) + `{{title}}`. No frontmatter — metadata lives in the sister toml.
fn render_record_md(canonical_id: &str, title: &str) -> anyhow::Result<String> {
    Ok(crate::install::asset_text("templates/knowledge.md")?
        .replace("{{ref}}", canonical_id)
        .replace("{{title}}", title))
}

/// The knowledge fileset: sister TOML, prose body, and `<id>-<slug>` symlink, all
/// relative to the kind's tree root — structurally `backlog_scaffold`. The `kind`
/// decides the toml template (the per-kind facet + seed status); the md and symlink
/// are kind-uniform. Shared by all six `Kind`s via their scaffold closure.
fn record_scaffold(kind: RecordKind, ctx: &ScaffoldCtx<'_>) -> anyhow::Result<Fileset> {
    let id = ctx.id;
    let name = format!("{id:03}");
    Ok(vec![
        Artifact::File {
            rel_path: PathBuf::from(format!("{name}/{RECORD_STEM}-{name}.toml")),
            body: render_record_toml_seed(kind, id, ctx.slug, ctx.title, ctx.date)?,
        },
        Artifact::File {
            rel_path: PathBuf::from(format!("{name}/{RECORD_STEM}-{name}.md")),
            body: render_record_md(ctx.canonical, ctx.title)?,
        },
        Artifact::Symlink {
            rel_path: PathBuf::from(format!("{name}-{}", ctx.slug)),
            target: name,
        },
    ])
}

// ---------------------------------------------------------------------------
// Prefix → kind resolution (FR-004) — the shared `show`/`status` auto-detect
// ---------------------------------------------------------------------------

/// SL-197 P4: the `RecordKind` prefixes joined with "/" for the `resolve_ref` error
/// message. When a 7th kind is added in PHASE-02, the message auto-includes it.
fn record_prefix_list_slash() -> String {
    RecordKind::ALL
        .iter()
        .map(|k| k.prefix())
        .collect::<Vec<_>>()
        .join("/")
}

/// Resolve a canonical record ref (`ASM-007` / `dec-3`) into its `(RecordKind, id)`
/// — the prefix auto-detect shared by `show` and `status` (FR-004, design §6).
/// Split on the LAST `-`, upper-case the prefix (`dec-3` is tolerated, mirroring
/// `backlog::parse_ref`), resolve it via [`RecordKind::from_prefix`], and parse the
/// numeric tail (`DEC-7` and `DEC-007` both yield 7). The six counters are
/// independent, so the prefix is load-bearing for disambiguation (`ASM-1` ≠ `DEC-1`).
/// An unknown prefix or a non-numeric tail is a hard error — never an implicit create.
pub(crate) fn resolve_ref(reference: &str) -> anyhow::Result<(RecordKind, u32)> {
    let (prefix, tail) = reference.rsplit_once('-').with_context(|| {
        format!("`{reference}` is not a canonical record ref (expected e.g. ASM-007)")
    })?;
    let kind = RecordKind::from_prefix(&prefix.to_uppercase()).with_context(|| {
        format!(
            "unknown record prefix `{prefix}` in `{reference}` (expected {})",
            record_prefix_list_slash()
        )
    })?;
    let id: u32 = tail
        .parse()
        .with_context(|| format!("`{tail}` is not a numeric id in `{reference}`"))?;
    Ok((kind, id))
}

/// The union of all seven kinds' status vocabularies — the cross-kind `--status`
/// known-set for `knowledge list` (design §6: the validator admits any token that is
/// in-vocab for ANY kind, so `-s superseded` spans DEC + CON). De-duplicated, in a
/// stable `RecordKind::ALL` × vocab order.
fn union_statuses() -> Vec<&'static str> {
    let mut union: Vec<&'static str> = Vec::new();
    for kind in RecordKind::ALL {
        for &status in statuses(kind) {
            if !union.contains(&status) {
                union.push(status);
            }
        }
    }
    union
}

// ---------------------------------------------------------------------------
// Read: per-kind tree → validated records (total over a missing dir)
// ---------------------------------------------------------------------------

/// Read ONE record's `record-<NNN>.toml` into a validated [`KnowledgeRecord`] — the
/// single-id read shared by `read_kind`'s loop and `show` (DRY: one parse path). The
/// caller owns kind disambiguation (`resolve_ref`). A missing file is a hard error
/// (the id must already be reserved — `show` never implicitly creates), mirroring
/// `backlog::read_item`.
fn read_record(root: &Path, kind: RecordKind, id: u32) -> anyhow::Result<KnowledgeRecord> {
    let dir = record_dir(root, kind, id);
    let path = dir.join(format!("{RECORD_STEM}-{id:03}.toml"));
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("record not found at {}", path.display()))?;
    let raw: RawRecordToml = dtoml::parse_entity_toml(&text, kind.prefix(), id)
        .with_context(|| format!("Failed to parse {}", path.display()))?;
    let mut record = validate(raw)?;
    record.tier1 = crate::relation::tier1_edges(kind.kind(), &text)?;
    let md_path = dir.join(format!("{RECORD_STEM}-{id:03}.md"));
    record.body = std::fs::read_to_string(&md_path)
        .with_context(|| format!("Failed to read {}", md_path.display()))?;
    Ok(record)
}

/// The kind-module accessor for relation edges (SL-096 PHASE-01): read one record
/// and return its tier-1 relation edges. Delegates to [`read_record`].
pub(crate) fn relation_edges(
    root: &Path,
    kind: RecordKind,
    id: u32,
) -> anyhow::Result<Vec<crate::relation::RelationEdge>> {
    let record = read_record(root, kind, id)?;
    Ok(record.tier1)
}

/// Read every record under one kind's tree into validated [`KnowledgeRecord`]s. Rides
/// `entity::scan_ids` (numeric dirs only; a MISSING tree → empty set, the total-function
/// tolerance), then parses + `validate`s each `record-NNN.toml`. Mirrors
/// `backlog::read_kind`.
fn read_kind(root: &Path, kind: RecordKind) -> anyhow::Result<Vec<KnowledgeRecord>> {
    let tree = root.join(kind.kind().dir);
    let mut records = Vec::new();
    for id in entity::scan_ids(&tree)? {
        records.push(read_record(root, kind, id)?);
    }
    Ok(records)
}

/// Read every record across ALL FOUR trees (cross-kind), in `RecordKind::ALL` order —
/// the corpus `list` surveys. Mirrors `backlog::read_all`.
fn read_all(root: &Path) -> anyhow::Result<Vec<KnowledgeRecord>> {
    let mut records = Vec::new();
    for kind in RecordKind::ALL {
        records.extend(read_kind(root, kind)?);
    }
    Ok(records)
}

// ---------------------------------------------------------------------------
// `knowledge new` — reserve an id + scaffold the seeded record
// ---------------------------------------------------------------------------

/// `doctrine knowledge new <record_kind> [title] [--slug]` — allocate the next id in
/// the kind's namespace and scaffold the seeded record (default status, empty
/// `[facet]`, empty `[evidence]`). Thin shell (mirrors `backlog::run_new`): resolve
/// the root + title + slug, stamp today, mint above the trunk ids, print the canonical
/// id + dir.
pub(crate) fn run_new(
    path: Option<PathBuf>,
    record_kind: RecordKind,
    title: Option<String>,
    slug: Option<String>,
) -> anyhow::Result<()> {
    let root = crate::root::find(path, &crate::root::default_markers())?;
    let title = crate::input::resolve_title(title)?;
    let slug = crate::input::resolve_slug(&title, slug)?;
    let (id, dir) = create_record(&root, record_kind, &title, &slug, entity::no_midpoint())?;
    writeln!(
        io::stdout(),
        "Created {}: {}",
        record_kind.canonical_id(id),
        dir.display()
    )?;
    Ok(())
}

/// Create a knowledge record at a freshly reserved id, exposing the **id-claim
/// midpoint** (SL-233 DEC-086 steps 2–4). Returns the minted id and its dir.
///
/// The one fresh-creation path for the seven kinds: `knowledge new` passes
/// [`entity::no_midpoint`], and the design-run checkpoint passes a closure that
/// journals the claimed canonical id before any byte is written. Refactored out
/// of `run_new` rather than added beside it — a second reservation+scaffold path
/// is exactly the parallel implementation that drifts.
pub(crate) fn create_record(
    root: &Path,
    record_kind: RecordKind,
    title: &str,
    slug: &str,
    on_reserved: impl FnMut(u32, &str) -> anyhow::Result<()>,
) -> anyhow::Result<(u32, PathBuf)> {
    let trunk_ids = crate::git::trunk_entity_ids(root, record_kind.kind().dir)?;
    let (backend, mut reserved) =
        crate::reserve::backend(root, record_kind.kind(), crate::install::prompt_confirm)?;
    let date = crate::clock::today();
    let out = entity::materialise_fresh_hooked(
        record_kind.kind(),
        record_kind.scaffold(),
        &*backend,
        root,
        &Inputs {
            slug,
            title,
            date: &date,
        },
        &trunk_ids,
        &mut reserved,
        on_reserved,
    )?;
    let id = out
        .eid
        .numeric_id()
        .context("knowledge kind must yield a numeric id")?;
    Ok((id, out.dir))
}

/// Scaffold a record into an **already-reserved** id (SL-233 DEC-086 step 4, on
/// resume).
///
/// The reservation is the caller's — it was claimed and journalled before the
/// crash, so this must not claim a second one. `InExisting` placement is exactly
/// that: no claim, no allocation, and it refuses to clobber, so a resume that
/// races a completed write reports rather than overwrites.
pub(crate) fn materialise_record_at(
    root: &Path,
    record_kind: RecordKind,
    id: u32,
    title: &str,
    slug: &str,
) -> anyhow::Result<()> {
    let date = crate::clock::today();
    entity::materialise(
        record_kind.kind(),
        record_kind.scaffold(),
        &crate::entity::LocalFs,
        root,
        &MaterialiseRequest::InExisting { id },
        &Inputs {
            slug,
            title,
            date: &date,
        },
        &[],
        &mut entity::local_reserved(),
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// `knowledge show` / `knowledge inspect` — reassemble one record (table | json)
// ---------------------------------------------------------------------------

/// Render the metadata portion of a [`KnowledgeRecord`] — a PURE fn of the record's
/// OWN local state ("cannot go stale"), shared by `format_show` and `format_inspect`.
///
/// Delegates to [`format_metadata_with_facet`] with the facet block the whole-facet
/// render produces, so `knowledge show`'s bytes cannot move: the only production
/// caller passes exactly what the inlined line computed (PHASE-01 `EX-7` / C2, with
/// `tests/e2e_knowledge_cli_golden.rs` green and UNEDITED as the proof).
fn format_metadata(record: &KnowledgeRecord) -> Vec<String> {
    format_metadata_with_facet(record, &format_facet(&record.facet, TierFilter::All))
}

/// `format_metadata`'s parts with the `[facet]` element SUPPLIED BY THE CALLER —
/// the addressable slot the composed read writes a marker into (D6, D-h).
///
/// The slot is NAMED, never indexed: the facet element sits at index 3 or 4
/// depending on whether the record has tags (the `tags` push above it is
/// conditional), so substituting "element 4" would be both a latent bug and an
/// unnamed magic index (STD-001).
fn format_metadata_with_facet(record: &KnowledgeRecord, facet_block: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    parts.push(format!(
        "{} — {}\n",
        record.record_kind.canonical_id(record.id),
        record.title
    ));
    parts.push(format!(
        "{} · {} · {}\n",
        record.slug,
        record.record_kind.as_str(),
        record.status,
    ));
    parts.push(format!(
        "created {} · updated {}\n",
        record.created, record.updated
    ));
    if !record.tags.is_empty() {
        parts.push(format!("tags: {}\n", record.tags.join(", ")));
    }
    parts.push(facet_block.to_owned());
    parts.push(format_evidence(&record.evidence));
    // shapes, spawns, governed_by, supports, disputes axes
    for label in [
        crate::relation::RelationLabel::Shapes,
        crate::relation::RelationLabel::Spawns,
        crate::relation::RelationLabel::GovernedBy,
        crate::relation::RelationLabel::Supports,
        crate::relation::RelationLabel::Disputes,
    ] {
        let targets = crate::relation::targets_for(&record.tier1, label);
        if !targets.is_empty() {
            let targets_str = targets.join(", ");
            parts.push(format!("{}: [{}]\n", label.name(), targets_str));
        }
    }
    parts
}

/// Render a [`KnowledgeRecord`] for `show` — metadata + prose body.
fn format_show(record: &KnowledgeRecord) -> String {
    let mut parts = format_metadata(record);
    parts.push(format!("\n{}", record.body));
    parts.concat()
}

/// Render a [`KnowledgeRecord`] for `inspect` — metadata only, no prose body.
fn format_inspect(record: &KnowledgeRecord) -> String {
    format_metadata(record).concat()
}

/// One `  key: value` show line for an optional text/enum field — emitted only when
/// present (absent fields are silent, unlike the round-trip render which seeds `""`).
fn show_opt_line(key: &str, value: Option<&str>) -> String {
    match value {
        Some(v) => format!("  {key}: {v}\n"),
        None => String::new(),
    }
}

/// One `  key: a, b` show line for a list field — emitted only when non-empty.
fn show_list_line(key: &str, xs: &[String]) -> String {
    if xs.is_empty() {
        String::new()
    } else {
        format!("  {key}: {}\n", xs.join(", "))
    }
}

/// Render the `[facet]` block for `show` — the fields `tier` keeps, in the authored
/// table's order, under a `\n[facet]\n` header that appears only when the body is
/// non-empty.
///
/// This arm CONCEALS what the JSON arm emits: an absent field and an empty list
/// both render nothing at all, so the header disappears with them. A concept (no
/// rows) and a facet whose kept fields are all absent both return `""`, which is
/// why `show` prints no `[facet]` block for either.
///
/// Takes no empty-state argument beside `tier` (D6): a filter that keeps nothing
/// renders nothing, and the marker that stands in its place is composed one layer
/// up, in the caller that holds the record reference and the root.
fn format_facet(facet: &RecordFacet, tier: TierFilter) -> String {
    let body: String = facet_field_values(facet, tier)
        .iter()
        .map(|field| match &field.value {
            FacetValue::Text(text) => show_opt_line(field.key, Some(text)),
            FacetValue::List(items) => show_list_line(field.key, items),
            FacetValue::Absent => String::new(),
        })
        .collect();
    if body.is_empty() {
        String::new()
    } else {
        format!("\n[facet]\n{body}")
    }
}

/// Render the shared `[evidence]` block for `show` — the populated axes only, under a
/// header that appears only when at least one axis is non-empty.
fn format_evidence(e: &Evidence) -> String {
    let body = [
        show_list_line("supports", &e.supports),
        show_list_line("contradicts", &e.contradicts),
        show_list_line("notes", &e.notes),
    ]
    .concat();
    if body.is_empty() {
        String::new()
    } else {
        format!("\n[evidence]\n{body}")
    }
}

/// The record as a JSON object — the flat identity, the kind-dispatched `[facet]`,
/// the shared `[evidence]` and the relationship axes, with `body` gated by
/// `with_body`.
///
/// The **inner** object, not the `{kind, knowledge}` envelope: `show_json`
/// serialises this inside that envelope, and a composed render level can add its
/// own keys to it. One projection, two callers.
///
/// The validated record's fields are private, so the JSON is projected here rather
/// than derived wholesale. Pure over the record's own state (no cross-corpus scan).
/// `serde_json` sorts object keys.
///
/// Takes no empty-state argument, for the same reason neither facet renderer does
/// (D6): the marker that stands in for an empty render is composed one layer up,
/// where the record reference and the root are in hand.
fn show_value(record: &KnowledgeRecord, with_body: bool) -> serde_json::Value {
    let mut inner = serde_json::Map::new();
    inner.insert(
        "id".into(),
        serde_json::json!(record.record_kind.canonical_id(record.id)),
    );
    inner.insert(
        "record_kind".into(),
        serde_json::json!(record.record_kind.as_str()),
    );
    inner.insert("slug".into(), serde_json::json!(record.slug));
    inner.insert("title".into(), serde_json::json!(record.title));
    inner.insert("status".into(), serde_json::json!(record.status));
    inner.insert("created".into(), serde_json::json!(record.created));
    inner.insert("updated".into(), serde_json::json!(record.updated));
    inner.insert("tags".into(), serde_json::json!(record.tags));
    if with_body {
        inner.insert("body".into(), serde_json::json!(record.body));
    }
    inner.insert("facet".into(), facet_json(&record.facet, TierFilter::All));
    inner.insert(
        "evidence".into(),
        serde_json::json!({
            "supports": record.evidence.supports,
            "contradicts": record.evidence.contradicts,
            "notes": record.evidence.notes,
        }),
    );
    inner.insert("relationships".into(), serde_json::json!({
        "shapes": crate::relation::targets_for(&record.tier1, crate::relation::RelationLabel::Shapes),
        "spawns": crate::relation::targets_for(&record.tier1, crate::relation::RelationLabel::Spawns),
        "governed_by": crate::relation::targets_for(&record.tier1, crate::relation::RelationLabel::GovernedBy),
        "supports": crate::relation::targets_for(&record.tier1, crate::relation::RelationLabel::Supports),
        "disputes": crate::relation::targets_for(&record.tier1, crate::relation::RelationLabel::Disputes),
    }));
    serde_json::Value::Object(inner)
}

/// Render the `Json` for show (`with_body=true`) or inspect (`with_body=false`) —
/// `show_value` inside the shared `{kind, …}` envelope (the `backlog::show_json`
/// precedent).
fn show_json(record: &KnowledgeRecord, with_body: bool) -> anyhow::Result<String> {
    let value = serde_json::json!({
        "kind": "knowledge",
        "knowledge": show_value(record, with_body),
    });
    serde_json::to_string_pretty(&value).context("failed to serialize knowledge show JSON")
}

/// The `[facet]` JSON object for the fields `tier` keeps — **every** such field
/// present, so the shape is stable per kind: an absent text/closed field is `null`
/// and an empty list is `[]`.
///
/// This arm EMITS what the text arm conceals, and that asymmetry is deliberate and
/// byte-pinned by the `show --json` golden. `FacetValue::Absent` becomes `null`;
/// `FacetValue::List(vec![])` becomes `[]` and must never collapse into `null`.
///
/// Concept falls out for free rather than by special case: no rows means an empty
/// map, which is the `{}` the golden expects. Key order needs no thought —
/// `serde_json` is not built with `preserve_order`, so objects are `BTreeMap`-backed
/// and keys sort however they are inserted.
fn facet_json(facet: &RecordFacet, tier: TierFilter) -> serde_json::Value {
    let mut object = serde_json::Map::new();
    for field in facet_field_values(facet, tier) {
        let value = match field.value {
            FacetValue::Text(text) => serde_json::Value::String(text),
            FacetValue::List(items) => {
                serde_json::Value::Array(items.into_iter().map(serde_json::Value::String).collect())
            }
            FacetValue::Absent => serde_json::Value::Null,
        };
        object.insert(field.key.to_owned(), value);
    }
    serde_json::Value::Object(object)
}

// ---------------------------------------------------------------------------
// The composed read (SL-246 §5.2, D6) — the per-record producers, then the block.
//
// This is the ONLY layer that knows WHICH record is being rendered and may touch
// the disk, so all three of DEC-149 + STD-003's empty-state markers are composed
// HERE and nowhere else. Neither leaf renderer (`format_facet` / `facet_json`)
// takes an empty-state argument: that parameter WAS the F-23 defect, because it
// had no route to the `Full` level on either arm (`show_value` and
// `format_show` → `format_metadata` carry no policy).
//
// Both arms read their state decision off ONE function (`facet_marker`) and share
// ONE spelling per state, so they CANNOT disagree about which empty state a record
// is in (I6, X5). That is structural, not a pair of assertions that agree today.
// ---------------------------------------------------------------------------

/// Which of DEC-149 + STD-003's empty states a record's facet is in, read off
/// `facet_fields`' own return rather than a second match on the kind (EX-2,
/// DEC-262).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FacetState {
    /// The kind carries no facet fields at all — a design fact, not a gap.
    ByDesign,
    /// The kind has fields, but none survives the tier or every survivor is blank.
    Unfilled,
    /// Hand it to the leaf renderer; no marker.
    Renders,
}

/// `kind` decides by-design off the UNFILTERED table; `kept` (the tier-filtered
/// projection) decides unfilled.
///
/// **The order of the two tests is load-bearing.** An `all`-shaped predicate is
/// vacuously true over an empty set, so a `CPT` would read as `Unfilled` if the
/// by-design test did not run first. And testing by-design AFTER the filter would
/// collide the two states the moment a tier selects nothing for a kind that DOES
/// have a facet: `facet_fields(Evidence)` and `facet_fields(Hypothesis)` have no
/// `Argument` rows at all, so under `TierFilter::Only(Tier::Argument)` — which the
/// type admits today — their filtered set is empty while their table is not, and
/// an `EVD` would claim "no facet by design", which is a lie.
fn facet_state(kind: RecordKind, kept: &[FacetField]) -> FacetState {
    if facet_fields(kind).is_empty() {
        return FacetState::ByDesign;
    }
    if kept.iter().all(|field| field.value.is_blank()) {
        return FacetState::Unfilled;
    }
    FacetState::Renders
}

/// The divisor for the unfilled marker's prose-size hint — DECIMAL KB, matching
/// DEC-149's measured figure for `QUE-206` (a 6744-byte body reads `6.7 KB`; the
/// binary divisor would say `6.6`). One named definition (STD-001).
const PROSE_SIZE_DIVISOR: f64 = 1000.0;

/// The prose-size hint: the size of the body a reader can fall back to when the
/// facet says nothing.
fn prose_size(bytes: usize) -> String {
    #[expect(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a KB hint is approximate by construction; no safe std usize->f64 API"
    )]
    let kb = bytes as f64 / PROSE_SIZE_DIVISOR;
    format!("{kb:.1} KB")
}

/// DEC-149's by-design marker: the kind has no facet at all, and that is a design
/// fact rather than an authoring gap.
///
/// A BARE constant — no size hint, no reference — per design §5.2's table. DEC-149's
/// *body* sketches a different spelling and gives this marker a prose size too; the
/// design's table supersedes the sketch on spelling (§7.1) and the plan's `EX-2`
/// agrees, attaching the hint to the UNFILLED state only.
const FACET_BY_DESIGN_MARKER: &str = "(no facet by design — a concept rides its prose body)";

/// DEC-149's unfilled marker: the kind HAS facet fields and every one the tier
/// keeps is blank. The honest minimum — it states the gap and compensates for
/// nothing, naming the prose the reader can fall back to and the command that
/// shows it.
fn unfilled_facet_marker(reference: &str, prose_bytes: usize) -> String {
    format!(
        "(no facet recorded — {} of prose: doctrine knowledge show {reference})",
        prose_size(prose_bytes)
    )
}

/// STD-003's disclosure: the record could not be read. Names BOTH the reason and
/// the path, never a silent skip — `read_record`'s own `with_context` already
/// spells exactly the design's words ("record not found at {path}" / "Failed to
/// parse {path}").
///
/// The plain `Display`, never `{err:#}`: the alternate form chains every cause with
/// newlines, and a newline inside a marker breaks the block.
fn unreadable_marker(err: &anyhow::Error) -> String {
    format!("(unreadable: {err})")
}

/// The one-line identity every composed entry opens with, at EVERY level — the
/// single definition PHASE-04 goldens (STD-001, D-i). Names the reference the
/// reader can `knowledge show`, and the caption that says why this record is here
/// (DEC-147: text, not a `RelationLabel`, so depth-N paths need no renderer change).
///
/// One spelling for all three levels rather than a per-level variant: at `Full`
/// this repeats the id that `format_metadata`'s own first line carries, and that
/// mild redundancy is cheaper than two shapes for PHASE-04 to pin and a reader to
/// learn.
fn entry_header(selected: &SelectedRecord) -> String {
    format!("{} ({})\n", selected.reference, selected.caption)
}

/// A marker in the TEXT arm's facet slot. Mirrors `format_facet`'s own frame — a
/// blank line, then the content — so the marker sits exactly where the block it
/// stands in for would have (D-h: the slot is named, never indexed).
fn facet_marker_block(marker: &str) -> String {
    format!("\n{marker}\n")
}

/// A marker in the JSON arm's `facet` slot, IN PLACE of the field object, at BOTH
/// levels (EX-3). Never a sibling key: writing it over the slot is what keeps
/// `Full`'s entry exactly `show_value`'s keys plus `caption`, with nothing bolted
/// onto the payload to carry a marker — the F-23 fix.
fn facet_marker_value(marker: &str) -> serde_json::Value {
    serde_json::json!({ "marker": marker })
}

/// What a reading level asks of a record: which tier's facet fields, and whether
/// the WHOLE record (prose body included) rides along. `None` is `Skip` — the
/// identity only, with nothing read.
///
/// The ONE definition of the level → tier mapping (STD-001), shared by both arms,
/// so neither can render a different tier than the other for the same level.
fn level_reading(level: KnowledgeLevel) -> Option<(TierFilter, bool)> {
    match level {
        KnowledgeLevel::Skip => None,
        KnowledgeLevel::Facets => Some((TierFilter::Only(Tier::Deciding), false)),
        KnowledgeLevel::Full => Some((TierFilter::All, true)),
    }
}

/// The SINGLE read the composed render performs (A-1) — resolve the reference,
/// then read the record. Both arms and both reading levels route through here, so
/// a later facet-only read at `Facets` (design §5.6 / C7, which no PHASE-03
/// criterion mandates) is this one function's change and no caller's. Deferred to
/// `CHR-074` (RV-372 `F-3`); note `DEC-149`'s unfilled marker needs the body's
/// SIZE, not the body, so `fs::metadata` serves both.
///
/// A `resolve_ref` failure is RETURNED, never `?`-propagated out of a producer:
/// both callers route it to the same unreadable marker a read failure gets (D-d).
/// Selection only ever emits record prefixes, so it is unreachable in practice —
/// but totality is literal and STD-003 forbids the silent skip.
fn read_selected(root: &Path, reference: &str) -> anyhow::Result<KnowledgeRecord> {
    let (kind, id) = resolve_ref(reference)?;
    read_record(root, kind, id)
}

/// The marker a read record's facet stands behind, or `None` when it renders.
///
/// The ONE state decision and the ONE spelling, consumed by BOTH arms — which is
/// what makes I6's two-arm clause hold by construction rather than by two sets of
/// assertions that happen to agree (EX-2).
fn facet_marker(record: &KnowledgeRecord, tier: TierFilter) -> Option<String> {
    match facet_state(record.record_kind, &facet_field_values(&record.facet, tier)) {
        FacetState::Renders => None,
        FacetState::ByDesign => Some(FACET_BY_DESIGN_MARKER.to_owned()),
        FacetState::Unfilled => Some(unfilled_facet_marker(
            &record.record_kind.canonical_id(record.id),
            record.body.len(),
        )),
    }
}

/// The TEXT arm's facet slot content: the rendered block, or the marker that
/// stands in for it.
fn facet_slot(record: &KnowledgeRecord, tier: TierFilter) -> String {
    match facet_marker(record, tier) {
        Some(marker) => facet_marker_block(&marker),
        None => format_facet(&record.facet, tier),
    }
}

/// The JSON arm's `facet` slot value: the field object, or the marker in its place.
fn facet_slot_value(record: &KnowledgeRecord, tier: TierFilter) -> serde_json::Value {
    match facet_marker(record, tier) {
        Some(marker) => facet_marker_value(&marker),
        None => facet_json(&record.facet, tier),
    }
}

/// The identity keys a `Facets` (and `Skip`) entry carries — the reference and the
/// caption — plus the facet slot when the level read one. Exactly three keys at
/// `Facets`, exactly two at `Skip`.
fn identity_value(
    selected: &SelectedRecord,
    facet: Option<serde_json::Value>,
) -> serde_json::Value {
    let mut object = serde_json::Map::new();
    object.insert(
        "reference".to_owned(),
        serde_json::json!(selected.reference),
    );
    object.insert("caption".to_owned(), serde_json::json!(selected.caption));
    if let Some(facet) = facet {
        object.insert("facet".to_owned(), facet);
    }
    serde_json::Value::Object(object)
}

/// A `Full` entry: EXACTLY `show_value`'s keys plus `caption`, with the facet slot
/// written over (EX-3). No `reference` key — `show_value`'s `id` already carries
/// it, and "exactly `show_value`'s keys plus `caption`" is the criterion.
fn full_entry_value(
    record: &KnowledgeRecord,
    caption: &str,
    facet: serde_json::Value,
) -> serde_json::Value {
    let mut value = show_value(record, true);
    // `show_value` always returns an object; the guard is what keeps this total
    // without `unwrap`/`expect` (both denied) rather than a branch with meaning.
    if let Some(object) = value.as_object_mut() {
        object.insert("facet".to_owned(), facet);
        object.insert("caption".to_owned(), serde_json::json!(caption));
    }
    value
}

/// ONE inbound knowledge record, rendered for the text arm — TOTAL and NEVER
/// empty: every input yields an entry (EX-1).
///
/// The three floors, all composed here (EX-2): a record that cannot be read (or
/// whose reference will not resolve) yields the unreadable marker, by reason and
/// path; a record whose kind has no facet yields the by-design marker; a record
/// whose kept fields are all blank yields the unfilled marker with its prose-size
/// hint. There is no `Result`, no `Option`, and no early return that produces
/// nothing.
///
/// `Skip` renders the IDENTITY ONLY and reads nothing (D-c). No caller can reach
/// it — `render_block` returns before the map — but totality is literal.
pub(crate) fn render_record(
    root: &Path,
    selected: &SelectedRecord,
    level: KnowledgeLevel,
) -> String {
    let header = entry_header(selected);
    let Some((tier, whole_record)) = level_reading(level) else {
        return header;
    };
    let record = match read_selected(root, &selected.reference) {
        Ok(record) => record,
        Err(err) => {
            return format!("{header}{}", facet_marker_block(&unreadable_marker(&err)));
        }
    };
    let slot = facet_slot(&record, tier);
    if whole_record {
        let mut parts = vec![header];
        parts.extend(format_metadata_with_facet(&record, &slot));
        parts.push(format!("\n{}", record.body));
        parts.concat()
    } else {
        format!("{header}{slot}")
    }
}

/// ONE inbound knowledge record, projected for the JSON arm — TOTAL and NEVER
/// empty, the same three floors as `render_record` and the same `facet_marker`
/// decision behind them (EX-1, EX-2, I6).
///
/// The marker rides INSIDE `facet` at BOTH levels, never as a sibling key (EX-3).
/// On an unreadable record there is no `show_value` payload to write a marker
/// over, so the `Full` entry degrades to the identity plus the marker — it still
/// names the record and still discloses the reason (STD-003).
pub(crate) fn record_value(
    root: &Path,
    selected: &SelectedRecord,
    level: KnowledgeLevel,
) -> serde_json::Value {
    let Some((tier, whole_record)) = level_reading(level) else {
        return identity_value(selected, None);
    };
    match read_selected(root, &selected.reference) {
        Err(err) => identity_value(selected, Some(facet_marker_value(&unreadable_marker(&err)))),
        Ok(record) => {
            let facet = facet_slot_value(&record, tier);
            if whole_record {
                full_entry_value(&record, &selected.caption, facet)
            } else {
                identity_value(selected, Some(facet))
            }
        }
    }
}

/// X1's line for a subject nothing points at (D3). The reader ASKED, so silence
/// would read as a bug: the block says so explicitly and names what it was asked
/// about.
fn no_records_line(subject: &str) -> String {
    format!("(no knowledge records point at {subject})\n")
}

/// The knowledge block on the text arm: a MAP over `selected` through
/// `render_record`, never a filter. One record in, ONE entry out — that is what
/// makes I5's never-dropped clause a property of the SHAPE rather than a promise
/// (§9.5). No `filter_map`, no `?`, and no arm that yields zero entries for one
/// input.
///
/// Exactly TWO cases sit outside the map, and they are the only two: `Skip`
/// returns the empty string HAVING READ NOTHING, and an EMPTY `selected` returns
/// X1's line. Neither is a filter — every record in a non-empty `selected` still
/// yields exactly one entry.
pub(crate) fn render_block(
    root: &Path,
    subject: &str,
    selected: &[SelectedRecord],
    level: KnowledgeLevel,
) -> String {
    if matches!(level, KnowledgeLevel::Skip) {
        return String::new();
    }
    if selected.is_empty() {
        return no_records_line(subject);
    }
    selected
        .iter()
        .map(|record| render_record(root, record, level))
        .collect::<Vec<String>>()
        .join("\n")
}

/// The knowledge block on the JSON arm — the same MAP, and `None` at `Skip` so the
/// caller omits the key entirely (EX-5).
///
/// The two empties are distinct IN THE TYPE: `None` is `Skip`, `Some([])` is an
/// empty selection. So neither `"knowledge": null` nor `"knowledge": []` can
/// appear at `Skip` — there is no value for a caller to insert. `Skip` also reads
/// nothing.
///
/// No `subject` parameter: X1 on this arm IS the empty array, which says exactly
/// what the text arm's sentence says and needs no sentence to say it (D3).
pub(crate) fn knowledge_value(
    root: &Path,
    selected: &[SelectedRecord],
    level: KnowledgeLevel,
) -> Option<serde_json::Value> {
    if matches!(level, KnowledgeLevel::Skip) {
        return None;
    }
    Some(serde_json::Value::Array(
        selected
            .iter()
            .map(|record| record_value(root, record, level))
            .collect(),
    ))
}

/// Shared shell: root-find → resolve → read → render. The `format_table` fn and
/// `with_body` flag select the table renderer and whether JSON includes the prose body.
fn run_show_inspect(
    path: Option<PathBuf>,
    reference: &str,
    format: Format,
    format_table: fn(&KnowledgeRecord) -> String,
    with_body: bool,
) -> anyhow::Result<()> {
    let root = crate::root::find(path, &crate::root::default_markers())?;
    let (kind, id) = resolve_ref(reference)?;
    let record = read_record(&root, kind, id)?;
    let out = match format {
        Format::Table => format_table(&record),
        Format::Json => show_json(&record, with_body)?,
    };
    write!(io::stdout(), "{out}")?;
    Ok(())
}

/// `doctrine knowledge show <ID> [--format table|json]` — metadata + prose body.
/// Thin shell: find the root, `resolve_ref` the id to its kind (prefix auto-detect),
/// read THAT record's single toml, render it to stdout. READ-ONLY — no mutation, no
/// cross-corpus scan (only the one record's file is opened).
pub(crate) fn run_show(
    path: Option<PathBuf>,
    reference: &str,
    format: Format,
) -> anyhow::Result<()> {
    run_show_inspect(path, reference, format, format_show, true)
}

/// `doctrine knowledge inspect <ID> [--format table|json]` — metadata only, no prose
/// body. Thin shell: same read path as `show`, rendered via `format_inspect`.
pub(crate) fn run_inspect(
    path: Option<PathBuf>,
    reference: &str,
    format: Format,
) -> anyhow::Result<()> {
    run_show_inspect(path, reference, format, format_inspect, false)
}

// ---------------------------------------------------------------------------
// `knowledge list` — cross-kind survey on the shared spine
// ---------------------------------------------------------------------------

/// One record projected to its faithful JSON list row (the `backlog::BacklogRow`
/// precedent). `id` is the prefixed canonical id; `record_kind`/`status` are the
/// kebab/vocab strings. The facet + evidence are list-irrelevant (they ride `show`),
/// so the list row stays flat.
#[derive(Debug, Serialize)]
struct RecordRow {
    id: String,
    record_kind: &'static str,
    status: String,
    slug: String,
    title: String,
}

/// The table columns `knowledge list` can show (`--columns` tokens over
/// `R = KnowledgeRecord` — non-capturing extractors, the prefixed id materialised in
/// the cell from the record's own kind+id). Declaration order is what the
/// unknown-column error lists.
const KN_COLUMNS: [listing::Column<KnowledgeRecord>; 6] = [
    listing::Column {
        name: "id",
        header: "id",
        cell: |r| r.record_kind.canonical_id(r.id),
        paint: listing::ColumnPaint::Fixed(owo_colors::DynColors::Ansi(
            owo_colors::AnsiColors::Cyan,
        )),
    },
    listing::Column {
        name: "kind",
        header: "kind",
        cell: |r| r.record_kind.as_str().to_string(),
        paint: listing::ColumnPaint::None,
    },
    listing::Column {
        name: "status",
        header: "status",
        cell: |r| r.status.clone(),
        paint: listing::ColumnPaint::ByValue(|r| listing::status_hue(&r.status)),
    },
    listing::Column {
        name: "tags",
        header: "tags",
        cell: |r| r.tags.join(", "),
        paint: listing::ColumnPaint::PerToken {
            split: |r| r.tags.clone(),
            render: listing::paint_tag,
        },
    },
    listing::Column {
        name: "slug",
        header: "slug",
        cell: |r| r.slug.clone(),
        paint: listing::ColumnPaint::None,
    },
    listing::Column {
        name: "title",
        header: "title",
        cell: |r| r.title.clone(),
        paint: listing::ColumnPaint::Alternate([listing::TITLE_EVEN, listing::TITLE_ODD]),
    },
];

/// The default visible set — slug-free (the SL-037 D4 convention); `--columns …,slug`
/// reveals it.
const KN_DEFAULT: &[&str] = &["id", "kind", "status", "title"];

/// Validate a stringly `--status` set against the cross-kind union vocabulary, via the
/// shared `listing::validate_statuses` (the opt-in surface — each list surface MUST
/// call it itself, mem.pattern.listing.validate-statuses-is-opt-in).
fn validate_statuses(given: &[String]) -> anyhow::Result<()> {
    listing::validate_statuses(given, &union_statuses())
}

/// Project a record to its [`listing::FilterFields`] for the shared substr/regex/status/
/// tag axes — the `backlog::key` precedent.
fn key(r: &KnowledgeRecord) -> listing::FilterFields {
    listing::FilterFields {
        canonical: r.record_kind.canonical_id(r.id),
        slug: r.slug.clone(),
        title: r.title.clone(),
        status: r.status.clone(),
        tags: r.tags.clone(),
    }
}

/// Faithful JSON rows (the prefixed id plus the flat list fields).
fn json_rows(records: &[KnowledgeRecord]) -> Vec<RecordRow> {
    records
        .iter()
        .map(|r| RecordRow {
            id: r.record_kind.canonical_id(r.id),
            record_kind: r.record_kind.as_str(),
            status: r.status.clone(),
            slug: r.slug.clone(),
            title: r.title.clone(),
        })
        .collect()
}

/// The `knowledge list` compute half — cross-kind, on the shared spine. `validate_statuses`
/// guards `--status` against the union vocab; `listing::build` resolves the filter +
/// format. The hide-set is PER-ITEM (`is_hidden(kind, status)`, design §7), which the
/// status-keyed `listing::retain` closure cannot express — so the hide drop is applied
/// here (mirroring retain's reveal rule: `--all` OR any explicit `--status` reveals),
/// then `retain` runs the shared substr/regex/status/tag axes with a no-op hide closure.
/// Rows sort by `(kind ordinal, id)` — the cross-kind grouping (no `needs`/`after`
/// ordering for records). Pure over the read corpus.
fn list_rows(root: &Path, mut args: ListArgs) -> anyhow::Result<String> {
    validate_statuses(&args.status)?;
    let render = args.render;
    let columns = args.columns.take();
    // DRIFT: this reveal rule reproduces `listing::retain`'s status-keyed reveal
    // (`--all` OR any explicit `--status`); if retain's rule changes, change it here too.
    let reveal_hidden = args.all || !args.status.is_empty();
    let (filter, format) = listing::build(args)?;
    let corpus = read_all(root)?;
    // Per-item hide-set (design §7): drop a settled-state record unless revealed. The
    // status-keyed `retain` closure cannot see the kind, so this runs first.
    let visible: Vec<KnowledgeRecord> = corpus
        .into_iter()
        .filter(|r| reveal_hidden || !is_hidden(r.record_kind, &r.status))
        .collect();
    // `retain` runs the remaining shared axes; hide is already applied, so its closure
    // is a no-op (`|_| false`).
    let mut records = listing::retain(visible, &filter, |_| false, key);
    records.sort_by_key(|r| (kind_ordinal(r.record_kind), r.id));
    match format {
        Format::Table => {
            let any_tagged = records.iter().any(|r| !r.tags.is_empty());
            let effective_default = listing::default_with_tags(KN_DEFAULT, any_tagged);
            let sel = listing::select_columns(&KN_COLUMNS, &effective_default, columns.as_deref())?;
            Ok(listing::render_columns(&records, &sel, render))
        }
        Format::Json => listing::json_envelope("knowledge", &json_rows(&records)),
    }
}

/// The cross-kind sort ordinal for a `RecordKind` — `RecordKind::ALL` declaration order
/// (ASM, DEC, QUE, CON), so `list` groups by kind then id.
fn kind_ordinal(kind: RecordKind) -> usize {
    RecordKind::ALL
        .iter()
        .position(|&k| k == kind)
        .unwrap_or(usize::MAX)
}

/// `doctrine knowledge list [CommonListArgs]` — the cross-kind survey verb (design §6),
/// on the shared spine. Thin shell: find the root, lower the args, print the rows
/// verbatim (`render_columns` carries its own trailing newline).
pub(crate) fn run_list(path: Option<PathBuf>, args: ListArgs) -> anyhow::Result<()> {
    let root = crate::root::find(path, &crate::root::default_markers())?;
    let out = list_rows(&root, args)?;
    write!(io::stdout(), "{out}")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// `knowledge status` — edit-preserving transition (no resolution coupling)
// ---------------------------------------------------------------------------

/// `doctrine knowledge status <ID> <state>` — transition one record's status in place
/// (design §6). Thin shell: find the root, `resolve_ref` the id to its kind, validate
/// `<state>` ∈ `statuses(kind)` and **REFUSE a foreign-kind state** (FR-002: a DEC
/// state on an ASM is rejected), then the shared `dep_seq::set_authored_status` writes
/// `status` + `updated` (no resolution coupling). Prints the canonical id + the new state.
pub(crate) fn run_status(
    path: Option<PathBuf>,
    reference: &str,
    state: &str,
    color: bool,
) -> anyhow::Result<()> {
    let root = crate::root::find(path, &crate::root::default_markers())?;
    let (kind, id) = resolve_ref(reference)?;
    set_record_status(&root, kind, id, state)?;
    writeln!(
        io::stdout(),
        "{}: {}",
        kind.canonical_id(id),
        crate::listing::status_colored(state, color)
    )?;
    Ok(())
}

/// The flag payload for [`run_edit`], grouped so the shell's signature stays
/// readable (the shape `memory::EditFields` already has). Borrowed throughout —
/// the CLI owns the strings for the length of the call.
pub(crate) struct EditFields<'a> {
    /// `--title`, raw. Trimmed and refused when empty by [`run_edit`].
    pub(crate) title: Option<&'a str>,
    /// `--tags a,b` — ADDITIVE merge, never a replace (SL-249 PHASE-08 D2).
    /// Removal and clearing stay with `doctrine tag set -d` / `tag clear`; one
    /// verb owning removal is cheaper than two spellings of it.
    pub(crate) tags: &'a [String],
    /// `--body`, raw (unresolved): `-` means "read stdin", anything else is
    /// used verbatim. Resolved by `input::resolve_body`.
    pub(crate) body: Option<&'a str>,
    /// `--body-mode`, resolved by `input::parse_body_mode`. Absent → `replace`.
    /// Never an edit on its own — see [`run_edit`]'s totality guard.
    pub(crate) body_mode: Option<&'a str>,
}

/// `doctrine knowledge edit <ID> [flags]` — the INVARIANT tier of the record
/// edit surface (SL-249 PHASE-08): title, tags, and the `.md` prose. Kind-blind
/// by construction — nothing below knows a `[facet]` field or dispatches on
/// `RecordKind`; that tier is a separate, kind-dispatched surface. For a concept
/// this verb is the whole edit surface, because a concept carries no facet by
/// design (DEC-172).
///
/// Like `memory::run_edit`, this touches TWO files and so is **not** atomic
/// across them. The mitigation is the write ORDERING, and the argument for it is
/// stated in full on `memory::run_edit` — not restated here: every fallible step
/// precedes every disk write, then the body lands before the TOML.
///
/// One open, one write (D4): title and tags are applied to ONE held
/// `DocumentMut` and it is written ONCE, so `updated` is stamped exactly once
/// per invocation and no torn intermediate state exists. A genuine no-op writes
/// nothing at all — all three concerns report a changed-flag and the TOML write
/// is gated on their disjunction.
///
/// One asymmetry, inherited rather than introduced: `dep_seq::apply_status`
/// REFUSES a record whose `title`/`updated` keys are missing (F-1 — all seven
/// scaffolds seed them, so an absent key is damage, and a tail insert would land
/// inside the trailing `[relationships]`), while `tag::apply_tags_set` self-heals
/// an absent `tags`. Both postures come from the existing seams.
pub(crate) fn run_edit(
    path: Option<PathBuf>,
    reference: &str,
    fields: &EditFields<'_>,
    writer: &mut impl Write,
) -> anyhow::Result<()> {
    // The totality guard sits AHEAD of the at-least-one-flag gate, as it does in
    // `memory::run_edit`: a lone `--body-mode` would otherwise fall through to
    // the generic message and say nothing about *why* it is not an edit. The
    // wording is `input`'s single const (STD-001).
    if fields.body_mode.is_some() && fields.body.is_none() {
        anyhow::bail!("{}", crate::input::BODY_MODE_REQUIRES_BODY);
    }
    if fields.title.is_none() && fields.tags.is_empty() && fields.body.is_none() {
        anyhow::bail!("`knowledge edit` requires at least one flag");
    }

    let root = crate::root::find(path, &crate::root::default_markers())?;
    let (kind, id) = resolve_ref(reference)?;

    // --- every fallible step, ahead of every write (I7) ---
    let title = match fields.title {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                anyhow::bail!("--title must not be empty");
            }
            Some(trimmed)
        }
        None => None,
    };
    // `normalize_tag` is the single WRITE chokepoint — a malformed tag is a hard
    // refusal naming the token, raised before the document is even opened.
    let adds: BTreeSet<String> = fields
        .tags
        .iter()
        .map(|t| crate::tag::normalize_tag(t))
        .collect::<anyhow::Result<_>>()?;
    let mode = fields
        .body_mode
        .map(crate::input::parse_body_mode)
        .transpose()?
        .unwrap_or(entity::BodyMode::Replace);
    let body = fields
        .body
        .map(|raw| crate::input::resolve_body(raw, &mut io::stdin()))
        .transpose()?;

    let toml_path = record_toml_path(&root, kind, id);
    let text = std::fs::read_to_string(&toml_path)
        .with_context(|| format!("record not found at {}", toml_path.display()))?;
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .with_context(|| format!("Failed to parse {}", toml_path.display()))?;

    // Both write cores mutate the held document IN MEMORY only, so a refusal
    // from either has written nothing.
    let today = crate::clock::today();
    let title_changed = match title {
        Some(t) => crate::dep_seq::apply_status(
            &mut doc,
            &[("title", t), ("updated", &today)],
            &format!(
                "malformed record {}: missing seeded `title`/`updated` \
                 — restore the missing keys and retry; the file is left untouched",
                kind.canonical_id(id)
            ),
        )?,
        None => false,
    };
    let tags_changed = if adds.is_empty() {
        false
    } else {
        crate::tag::apply_tags_set(&mut doc, &adds, &BTreeSet::new(), &today)?
    };

    // --- writes, body first (D5) ---
    let body_changed = match body {
        Some(ref prose) => write_record_body(&root, kind, id, prose, mode)?,
        None => false,
    };
    // A body-only edit needs this explicit stamp: neither TOML core can see the
    // prose tier. Idempotent when a core already stamped the same day. Root
    // `insert` is the edit-preserving idiom on a held document (CHR-019).
    if body_changed {
        doc.insert("updated", toml_edit::value(today.as_str()));
    }

    if title_changed || tags_changed || body_changed {
        crate::fsutil::write_atomic(&toml_path, doc.to_string().as_bytes())
            .with_context(|| format!("Failed to write {}", toml_path.display()))?;
    }

    // Post-state, in `run_status`'s shape: the canonical id and the value that
    // now stands.
    writeln!(
        writer,
        "{}: {}",
        kind.canonical_id(id),
        doc.get("title")
            .and_then(toml_edit::Item::as_str)
            .unwrap_or_default()
    )?;
    Ok(())
}

/// Give each `knowledge edit <kind>` flag its help from the kind's `facet_fields`
/// row, so the flag and `doctrine vocabulary` describe a field in the same words
/// and a closed field always lists its legal values. Args that name no field
/// (`id`, `--path`) pass through.
fn with_facet_help(kind: RecordKind) -> impl FnMut(clap::Arg) -> clap::Arg {
    move |arg| {
        let row = facet_fields(kind)
            .iter()
            .find(|row| row.name == arg.get_id().as_str());
        match row {
            Some(row) => arg.help(facet_flag_help(row)),
            None => arg,
        }
    }
}

/// One facet flag's help: the field's meaning, then how its shape is written.
fn facet_flag_help(row: &FacetFieldRow) -> String {
    match row.shape {
        FieldShape::Text => row.meaning.to_string(),
        FieldShape::Date => format!("{} YYYY-MM-DD; `\"\"` clears", row.meaning),
        FieldShape::List => format!("{} Comma-separated; bare flag clears", row.meaning),
        FieldShape::Closed(known) => {
            format!(
                "{} One of: {}; `\"\"` clears",
                row.meaning,
                known.join(", ")
            )
        }
    }
}

/// `doctrine knowledge edit <kind> <ID> [--<field> V]…` — the KIND-DISPATCHED
/// tier of the record edit surface (SL-249 PHASE-04), and the production caller
/// [`plan_facet_edits`] / [`apply_facet_edits`] were built for.
///
/// Every fallible step precedes every write (I7), and the order is load-bearing:
/// the concept refusal, the at-least-one-flag guard, the id↔subverb kind check
/// and the whole plan are all settled before the document is opened, so each of
/// `VT-5`'s four refusals leaves the record byte-identical.
///
/// No `updated` stamp (D9) — `I4` reserves that to `dep_seq::apply_status`, which
/// a facet-only edit does not reach.
pub(crate) fn run_facet_edit(
    path: Option<PathBuf>,
    kind: RecordKind,
    reference: &str,
    given: &[RawEdit<'_>],
    writer: &mut impl Write,
) -> anyhow::Result<()> {
    // D10 — a concept's `[facet]` is empty by design (DEC-173), so this subverb
    // exists only to name the remedy. Ahead of the flag guard because a concept
    // subverb declares no field flags at all: `given` is always empty here, and
    // the generic "requires at least one field flag" would say nothing useful.
    if kind == RecordKind::Concept {
        anyhow::bail!("concept records carry no facet fields; use `knowledge edit {reference}`");
    }
    if given.is_empty() {
        anyhow::bail!(
            "`knowledge edit {}` requires at least one field flag",
            kind.as_str()
        );
    }

    let root = crate::root::find(path, &crate::root::default_markers())?;
    let (actual, id) = resolve_ref(reference)?;
    let canonical = actual.canonical_id(id);
    // The subverb names a kind; the id carries one. A disagreement is the
    // caller's, and the refusal names the subverb that would have worked.
    if actual != kind {
        anyhow::bail!(
            "`{canonical}` is a {} record; use `knowledge edit {}`",
            actual.as_str(),
            actual.as_str()
        );
    }

    let edits = plan_facet_edits(kind, given)
        .map_err(|refusal| anyhow::anyhow!("{canonical}: {refusal}"))?;
    apply_facet_edits(&record_toml_path(&root, kind, id), &canonical, &edits)?;

    // Post-state in `run_edit`'s shape: the canonical id, then what now stands.
    let set: Vec<&str> = edits.iter().map(|edit| edit.field.name).collect();
    writeln!(writer, "{canonical}: {}", set.join(", "))?;
    Ok(())
}

/// A facet field's flag spelling — `_` → `-`. One derivation for the refusals
/// that name a flag and for the oracle that pins them (STD-001).
fn kebab_flag(field: &str) -> String {
    field.replace('_', "-")
}

/// The blank-value refusal, one sentence for `--by` and for the capture flag
/// (STD-001). `EX-4`'s actual claim: a settlement whose evidence is blank is
/// the 0-of-38 outcome wearing a green command, and `plan_facet_edits` reads
/// `Text("")` as a legitimate *clear*, so nothing downstream will catch it.
fn blank_settle_flag_refusal(flag: &str) -> String {
    format!(
        "`--{flag}` must not be blank — a settlement whose evidence is empty is \
         what `settle` exists to prevent; use `knowledge status` to move the token alone"
    )
}

/// `doctrine knowledge settle <ID> <state> --by WHO [--on DATE] [--answer V | --waiver-reason V]`
/// — the COUPLED transition (`DEC-178`, `DEC-062`): the disposition and the
/// status token move together, in one write, or neither moves.
/// `knowledge status` stays the uncoupled escape hatch, and every refusal below
/// names it or the `knowledge edit` verb that would have worked instead.
///
/// **Validation order is the contract** (`EX-5`, `I7`). Steps 1–4 are settled
/// before the record's file is opened at all, which is why a foreign state, an
/// unsettleable one, and a missing or blank capture refuse *identically*
/// against an id that names no record on disk — the only observable that
/// distinguishes "refused early" from "refused late without writing".
///
/// `on` is the disposition's date, `today` when absent (DEC-426). `updated` is
/// always today. `clock::today()` is called ONCE, so a defaulted `<state>_on` and
/// `updated` can never disagree by a midnight.
pub(crate) fn run_settle(
    args: &SettleArgs,
    color: bool,
    writer: &mut impl Write,
) -> anyhow::Result<()> {
    let (reference, state, by) = (args.id.as_str(), args.state.as_str(), args.by.as_str());
    let on = args.on.as_deref();
    let given = args.captures();
    // 1 — identity, from the reference alone.
    let root = crate::root::find(args.path.clone(), &crate::root::default_markers())?;
    let (kind, id) = resolve_ref(reference)?;
    let canonical = kind.canonical_id(id);

    // 2 — the kind's own status vocabulary. A foreign-kind state dies here, in
    // the check `set_record_status` also calls (EN-2's extraction).
    ensure_status_token(kind, state)?;

    // 3 — settleability, decided by the DERIVED set and not by the annotation
    // (EX-2: coverage is derived, never listed). This is where `accepted` dies
    // (EX-3, I5): by ABSENCE from the derivation, never by a guard naming the
    // token, so DEC-088's reservation is upheld by the derivation's shape
    // rather than by a check someone could later relax.
    let settleable: BTreeSet<&str> = derived_settleable(kind).into_iter().collect();
    anyhow::ensure!(
        settleable.contains(state),
        "`{state}` is not a settle transition for a {}; use `knowledge status`",
        kind.as_str()
    );
    // The annotation supplies ONLY the thing no naming rule derives: which
    // field holds the outcome. Its state set is pinned EQUAL to the derived one
    // (P-b), so a `None` here means "this state captures no text" and never
    // "this state is unknown" — which is why the two collapse safely and why
    // this is a lookup rather than an unwrap.
    let captures = settlements(kind)
        .iter()
        .find(|candidate| candidate.state == state)
        .and_then(|candidate| candidate.captures);

    // 4 — the capture flags. `--by` is required by clap but may still arrive
    // blank, and for an assumption it is the WHOLE evidence, so it is checked
    // on the same footing as the capture.
    anyhow::ensure!(!by.trim().is_empty(), "{}", blank_settle_flag_refusal("by"));
    if let Some(date) = on {
        anyhow::ensure!(
            crate::clock::is_date(date),
            "`--on`: `{date}` is not a date — expected YYYY-MM-DD"
        );
    }
    if let Some((wrong, _)) = given.iter().find(|(field, _)| Some(*field) != captures) {
        anyhow::bail!(
            "`--{}` is not part of settling a {} to `{state}`{}",
            kebab_flag(wrong),
            kind.as_str(),
            match captures {
                Some(field) => format!("; use `--{}`", kebab_flag(field)),
                None => " — that state captures no text, only `--by`".to_string(),
            }
        );
    }
    let captured = match captures {
        None => None,
        Some(field) => {
            let value = given
                .iter()
                .find(|(candidate, _)| *candidate == field)
                .map(|(_, value)| *value)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "settling {canonical} to `{state}` requires `--{}` — the disposition is \
                         part of resolving, not a field to fill in later",
                        kebab_flag(field)
                    )
                })?;
            anyhow::ensure!(
                !value.trim().is_empty(),
                "{}",
                blank_settle_flag_refusal(&kebab_flag(field))
            );
            Some((field, value))
        }
    };

    // 5 — the first disk touch. State-to-itself is checked BEFORE withdrawn
    // (D-D): an already-`waived` constraint is both cases at once, and D7's
    // remedy is the more actionable of the two messages.
    let record = read_record(&root, kind, id)?;
    anyhow::ensure!(
        record.status != state,
        "{canonical} is already `{state}`; a transition from a state to itself is not a \
         transition. To amend what was captured, use `knowledge edit {} --<field>` — that keeps \
         `{state}_on` meaning when it was settled rather than when the command last ran",
        kind.as_str()
    );
    anyhow::ensure!(
        !is_withdrawn(&record.status),
        "{canonical} is `{}`, which withdraws it from use; use `knowledge status` to bring it \
         back before settling it",
        record.status
    );

    // 6 — the raws. The actor and date keys are spelled FROM the state token,
    // which is the same derivation `derived_settleable` admitted it by.
    let today = crate::clock::today();
    let actor_key = format!("{state}{SETTLEMENT_ACTOR_SUFFIX}");
    let date_key = format!("{state}{SETTLEMENT_DATE_SUFFIX}");
    let mut raws: Vec<RawEdit<'_>> = Vec::new();
    if let Some((field, value)) = captured {
        raws.push(RawEdit {
            field,
            value: RawValue::Text(value.to_string()),
        });
    }
    raws.push(RawEdit {
        field: &actor_key,
        value: RawValue::Text(by.to_string()),
    });
    raws.push(RawEdit {
        field: &date_key,
        value: RawValue::Text(on.unwrap_or(&today).to_string()),
    });
    let edits = plan_facet_edits(kind, &raws)
        .map_err(|refusal| anyhow::anyhow!("{canonical}: {refusal}"))?;

    // 7 — ONE write of one document: the capture, the actor, the date, the
    // status and the stamp, or none of them (F-2).
    apply_settlement(
        &record_toml_path(&root, kind, id),
        &canonical,
        &edits,
        &[("status", state), ("updated", &today)],
        &malformed_status_hint(&canonical),
    )?;

    // 8 — post-state, in `run_status`'s and `run_facet_edit`'s shapes together.
    let set: Vec<&str> = edits.iter().map(|edit| edit.field.name).collect();
    writeln!(
        writer,
        "{canonical}: {} — {}",
        crate::listing::status_colored(state, color),
        set.join(", ")
    )?;
    Ok(())
}

/// The per-record directory — `root/<kind-dir>/<id:03>` — the layout every path
/// into one record's authored/prose files walks. Shared by `record_toml_path`,
/// `read_record`'s two paths, and `write_record_body` (STD-001).
fn record_dir(root: &Path, kind: RecordKind, id: u32) -> PathBuf {
    root.join(kind.kind().dir).join(format!("{id:03}"))
}

/// The authored `record-NNN.toml` for one record — the single derivation of that
/// path, shared by the status seam, the relation seam, and the design-run
/// checkpoint that writes both (STD-001).
pub(crate) fn record_toml_path(root: &Path, kind: RecordKind, id: u32) -> PathBuf {
    record_dir(root, kind, id).join(format!("{RECORD_STEM}-{id:03}.toml"))
}

/// The title of the record `reference` names — `None` when no record stands at
/// its path, an error (with its cause) when the ref or the record cannot be read.
///
/// Reads through [`read_record`], the canonical validated read, so a record the
/// corpus would refuse elsewhere is never presented as found here (STD-003,
/// RV-392 `F-3`). Absence is decided first, from the path, because
/// `read_record` reports a missing file as an error like any other.
pub(crate) fn record_title(root: &Path, reference: &str) -> anyhow::Result<Option<String>> {
    let (kind, id) = resolve_ref(reference)?;
    if !record_toml_path(root, kind, id).try_exists()? {
        return Ok(None);
    }
    Ok(Some(read_record(root, kind, id)?.title))
}

/// Write a record's `.md` prose tier (SL-249, DEC-086 step 5).
///
/// The ONE path to a record's prose (EX-4): `entity::write_body` takes `dir` +
/// `file` so kind layout stays with the caller, and the owner of knowledge
/// record layout is this module, not any calling shell. `mode` is the caller's
/// (SL-249 PHASE-08 D3) — the design-run checkpoint and `knowledge edit` differ
/// on it, and a direct `entity::write_body` call from either would re-derive the
/// `record-NNN.md` name.
pub(crate) fn write_record_body(
    root: &Path,
    kind: RecordKind,
    id: u32,
    text: &str,
    mode: entity::BodyMode,
) -> anyhow::Result<bool> {
    entity::write_body(
        &record_dir(root, kind, id),
        &format!("{RECORD_STEM}-{id:03}.md"),
        text,
        mode,
    )
}

/// `dep_seq::apply_status`'s F-1 bail sentence for a knowledge record — the
/// single source both `set_record_status` and `apply_settlement` pass in
/// (STD-001). `name` is what the message calls the record.
fn malformed_status_hint(name: &str) -> String {
    format!(
        "malformed record {name}: missing seeded `status`/`updated` \
         — restore the missing keys and retry; the file is left untouched"
    )
}

/// Transition one record's status through the edit-preserving seam, validating
/// `state` against the kind's own vocabulary and **refusing a foreign-kind
/// state** (FR-002). No resolution coupling: `status` and `updated`, nothing else.
pub(crate) fn set_record_status(
    root: &Path,
    kind: RecordKind,
    id: u32,
    state: &str,
) -> anyhow::Result<()> {
    ensure_status_token(kind, state)?;
    let today = crate::clock::today();
    let hint = malformed_status_hint(&format!("{id:03}"));
    crate::dep_seq::set_authored_status(
        &record_toml_path(root, kind, id),
        &[("status", state), ("updated", &today)],
        &hint,
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// `knowledge paths` — file paths for each knowledge record entity directory
// ---------------------------------------------------------------------------

/// `doctrine knowledge paths <ref>…` — resolve each ref to its entity directory
/// and print the root-relative paths according to the selection.
fn run_paths(
    path: Option<PathBuf>,
    refs: &[String],
    sel: &crate::paths::PathSelection,
) -> anyhow::Result<()> {
    use std::io::Write;
    let root = crate::root::find(path, &crate::root::default_markers())?;
    let mut all_lines: Vec<String> = Vec::new();
    for r in refs {
        let (kind, id) = resolve_ref(r)?;
        let name = format!("{id:03}");
        let entity_dir = root.join(kind.kind().dir).join(&name);
        let toml_name = format!("{RECORD_STEM}-{name}.toml");
        let md_name = format!("{RECORD_STEM}-{name}.md");
        let set = crate::paths::scan_entity_dir(
            &entity_dir,
            &entity_dir.join(&toml_name),
            Some(&entity_dir.join(&md_name)),
            &root,
        )?;
        let lines = crate::paths::select_paths(&set, sel)?;
        all_lines.extend(lines);
    }
    writeln!(io::stdout(), "{}", all_lines.join("\n"))?;
    Ok(())
}

// ── CLI dispatch ───────────────────────────────────────────────────────────

use crate::CommonListArgs;
use clap::Subcommand;

#[derive(Subcommand)]
pub(crate) enum KnowledgeCommand {
    /// Create a new knowledge record (assumption / decision / question / constraint / evidence / hypothesis / concept).
    New {
        kind: RecordKind,
        title: Option<String>,
        #[arg(long)]
        slug: Option<String>,
        #[arg(short = 'p', long)]
        path: Option<PathBuf>,
    },
    /// List knowledge records.
    List {
        #[command(flatten)]
        list: CommonListArgs,
        #[arg(short = 'p', long)]
        path: Option<PathBuf>,
    },
    /// Show one knowledge record (metadata + prose body).
    Show {
        #[command(flatten)]
        common: crate::CommonShowArgs,
    },
    /// Inspect one knowledge record's metadata only (no prose body).
    Inspect {
        #[command(flatten)]
        common: crate::CommonShowArgs,
    },
    /// Edit a knowledge record's title, tags, and prose body.
    Edit {
        /// Knowledge record reference — `ASM-007`, `DEC-012`, `CPT-001`.
        /// Optional only so the kind-dispatched subverbs can occupy the slot
        /// (D4); absent with no subverb is its own refusal.
        id: Option<String>,
        /// The kind-dispatched `[facet]` tier — `knowledge edit decision DEC-007
        /// --rationale …`. Neither `args_conflicts_with_subcommands` nor
        /// `subcommand_negates_reqs` is set: making `id` optional removes the
        /// requirement outright, so there is nothing left to negate (D4).
        #[command(subcommand)]
        facet: Option<Box<KnowledgeFacetEdit>>,
        /// Replace the title.
        #[arg(long)]
        title: Option<String>,
        /// Add tags (comma-separated). Additive — use `doctrine tag set -d` to remove.
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        /// New prose for the `.md` body; `-` reads stdin.
        #[arg(long)]
        body: Option<String>,
        /// How `--body` treats the existing prose: `replace` (default) or `append`.
        #[arg(long)]
        body_mode: Option<String>,
        #[arg(short = 'p', long)]
        path: Option<PathBuf>,
    },
    /// Set a knowledge record's status.
    Status {
        id: String,
        state: String,
        #[arg(short = 'p', long)]
        path: Option<PathBuf>,
    },
    /// Settle a knowledge record: move it to a resolving state and capture the
    /// disposition that resolves it, in one write.
    Settle(SettleArgs),

    /// Print the file paths of each knowledge record entity directory.
    Paths {
        /// Knowledge record reference(s) — `ASM-007`, `DEC-012`, etc.
        refs: Vec<String>,

        /// Show only the identity TOML file.
        #[arg(short = 't', long)]
        toml: bool,
        /// Show only the identity Markdown body.
        #[arg(short = 'm', long)]
        md: bool,
        /// Show the identity TOML + Markdown (equivalent to -t -m).
        #[arg(short = 'e', long)]
        entity: bool,
        /// Return only the first (primary) path per ref.
        #[arg(short = 's', long)]
        single: bool,

        /// Explicit project root (default: auto-detect).
        #[arg(short = 'p', long)]
        path: Option<PathBuf>,
    },
}

/// `doctrine knowledge settle <ID> <state> --by WHO [--answer V | --waiver-reason V]`.
///
/// A struct rather than inline variant fields, so [`captures`](Self::captures)
/// can own the one argv→capture mapping — the seam the flag oracle reads, and
/// the tier at which a flag declared but never mapped would otherwise write
/// nothing in silence.
///
/// The capture flags are declared by their facet field's OWN name, kebab-cased
/// (§5.2, refining `DEC-178`'s illustrative `--reason`), and pinned to
/// `Settlement.captures` by a test — a fifth settlement cannot ship
/// unreachable.
#[derive(clap::Args)]
pub(crate) struct SettleArgs {
    /// Knowledge record reference — `QUE-005`, `ASM-007`, `CON-012`.
    id: String,
    /// The resolving state: `answered`, `validated`, `invalidated`, `waived`.
    /// Every other state stays with `knowledge status`.
    state: String,
    /// Who settled it, not who is recording it — written to `<state>_by`.
    #[arg(long)]
    by: String,
    /// When it was settled (YYYY-MM-DD; default: today, UTC) — written to
    /// `<state>_on`. Give it when the decision predates this command.
    #[arg(long)]
    on: Option<String>,
    /// A question's answer — the disposition `answered` exists to capture.
    #[arg(long)]
    answer: Option<String>,
    /// A constraint's waiver reason — the disposition `waived` exists to capture.
    #[arg(long)]
    waiver_reason: Option<String>,
    /// Explicit project root (default: auto-detect).
    #[arg(short = 'p', long)]
    path: Option<PathBuf>,
}

impl SettleArgs {
    /// The capture flags argv actually carried, each paired with the facet
    /// field it names — the ONE argv→capture mapping (the shape
    /// [`KnowledgeFacetEdit::raw_edits`] uses one tier down).
    fn captures(&self) -> Vec<(&'static str, &str)> {
        [
            ("answer", self.answer.as_deref()),
            ("waiver_reason", self.waiver_reason.as_deref()),
        ]
        .into_iter()
        .filter_map(|(field, given)| given.map(|value| (field, value)))
        .collect()
    }
}

/// The reference + root every facet subverb takes. Flattened so the seven
/// variants declare it once (STD-001) and `id` stays the first positional.
#[derive(clap::Args)]
pub(crate) struct FacetEditTarget {
    /// Knowledge record reference — must be of the kind the subverb names.
    id: String,
    /// Explicit project root (default: auto-detect).
    #[arg(short = 'p', long)]
    path: Option<PathBuf>,
}

/// `doctrine knowledge edit <kind> <ID> [--<field> V]…` — one subverb per record
/// kind, whose flags are that kind's `[facet]` fields, kebab-cased.
///
/// The args stay clap-derive-declared, as the rest of this CLI is, and
/// `facet_fields` is their ORACLE rather than their source (D3): `VT-4` asserts
/// each subverb's arg names equal its kind's row, so the two cannot drift.
/// Generating them would mean the builder API for six commands alone — a second
/// idiom for the benefit of not typing thirty flag names once.
///
/// `List`-shaped fields are `Option<Vec<String>>` with `num_args = 0..` (D7): a
/// bare `Vec` cannot tell "flag absent" from "flag present, cleared", and `[]`
/// must be spellable. The cost is that `--applies-to` is greedy, so the id goes
/// first — as it does in every documented invocation.
#[derive(Subcommand)]
pub(crate) enum KnowledgeFacetEdit {
    /// Edit an assumption's facet fields.
    #[command(mut_args = with_facet_help(RecordKind::Assumption))]
    Assumption {
        #[command(flatten)]
        target: FacetEditTarget,
        #[arg(long)]
        claim: Option<String>,
        #[arg(long)]
        confidence: Option<String>,
        #[arg(long)]
        basis: Option<String>,
        #[arg(long)]
        validation_plan: Option<String>,
        #[arg(long)]
        validated_by: Option<String>,
        #[arg(long)]
        validated_on: Option<String>,
        #[arg(long)]
        invalidated_by: Option<String>,
        #[arg(long)]
        invalidated_on: Option<String>,
    },
    /// Edit a decision's facet fields.
    #[command(mut_args = with_facet_help(RecordKind::Decision))]
    Decision {
        #[command(flatten)]
        target: FacetEditTarget,
        #[arg(long)]
        context: Option<String>,
        #[arg(long)]
        choice: Option<String>,
        #[arg(long, num_args = 0.., value_delimiter = ',')]
        alternatives: Option<Vec<String>>,
        #[arg(long)]
        rationale: Option<String>,
        #[arg(long, num_args = 0.., value_delimiter = ',')]
        consequences: Option<Vec<String>>,
        #[arg(long)]
        decided_by: Option<String>,
        #[arg(long)]
        decided_on: Option<String>,
    },
    /// Edit a question's facet fields.
    #[command(mut_args = with_facet_help(RecordKind::Question))]
    Question {
        #[command(flatten)]
        target: FacetEditTarget,
        #[arg(long)]
        question: Option<String>,
        #[arg(long)]
        why_matters: Option<String>,
        #[arg(long)]
        answer: Option<String>,
        #[arg(long)]
        answered_by: Option<String>,
        #[arg(long)]
        answered_on: Option<String>,
    },
    /// Edit a constraint's facet fields.
    #[command(mut_args = with_facet_help(RecordKind::Constraint))]
    Constraint {
        #[command(flatten)]
        target: FacetEditTarget,
        #[arg(long)]
        statement: Option<String>,
        #[arg(long)]
        source: Option<String>,
        #[arg(long, num_args = 0.., value_delimiter = ',')]
        applies_to: Option<Vec<String>>,
        #[arg(long)]
        waiver_reason: Option<String>,
        #[arg(long)]
        waived_by: Option<String>,
        #[arg(long)]
        waived_on: Option<String>,
    },
    /// Edit an evidence record's facet fields.
    #[command(mut_args = with_facet_help(RecordKind::Evidence))]
    Evidence {
        #[command(flatten)]
        target: FacetEditTarget,
        #[arg(long)]
        datum: Option<String>,
        #[arg(long)]
        provenance: Option<String>,
        #[arg(long)]
        confidence: Option<String>,
    },
    /// Edit a hypothesis's facet fields.
    #[command(mut_args = with_facet_help(RecordKind::Hypothesis))]
    Hypothesis {
        #[command(flatten)]
        target: FacetEditTarget,
        #[arg(long)]
        proposition: Option<String>,
        #[arg(long)]
        predicts: Option<String>,
    },
    /// Refuse: concept records carry no facet fields.
    // The subverb exists only so the refusal can name the remedy, rather than
    // dying in `resolve_ref` with "`concept` is not a canonical record ref"
    // (D10 / DEC-173).
    Concept {
        #[command(flatten)]
        target: FacetEditTarget,
    },
}

/// One raw text assignment when the flag was given, nothing when it was absent.
/// `Some(String::new())` is the CLEAR, never "unset" — `DEC-170` forbids
/// clearing by omission, and `RawEdit` has no way to express it.
fn text_flag<'a>(field: &'a str, given: Option<&String>) -> Option<RawEdit<'a>> {
    given.map(|value| RawEdit {
        field,
        value: RawValue::Text(value.clone()),
    })
}

/// The list-shaped counterpart. `Some(vec![])` is the list clear, written `[]`.
fn list_flag<'a>(field: &'a str, given: Option<&Vec<String>>) -> Option<RawEdit<'a>> {
    given.map(|values| RawEdit {
        field,
        value: RawValue::List(values.clone()),
    })
}

impl KnowledgeFacetEdit {
    /// The kind the subverb names, the record it targets, and the raw field
    /// assignments it carries — the ONE argv→[`RawEdit`] mapping (D5).
    ///
    /// This is the phase's drift surface: a flag declared above but never mapped
    /// here satisfies `VT-4`'s name oracle and silently writes nothing. Only
    /// `VT-1`, which drives argv end to end and reads the record back, sees it.
    fn raw_edits(&self) -> (RecordKind, &FacetEditTarget, Vec<RawEdit<'static>>) {
        match *self {
            KnowledgeFacetEdit::Assumption {
                ref target,
                ref claim,
                ref confidence,
                ref basis,
                ref validation_plan,
                ref validated_by,
                ref validated_on,
                ref invalidated_by,
                ref invalidated_on,
            } => (
                RecordKind::Assumption,
                target,
                [
                    text_flag("claim", claim.as_ref()),
                    text_flag("confidence", confidence.as_ref()),
                    text_flag("basis", basis.as_ref()),
                    text_flag("validation_plan", validation_plan.as_ref()),
                    text_flag("validated_by", validated_by.as_ref()),
                    text_flag("validated_on", validated_on.as_ref()),
                    text_flag("invalidated_by", invalidated_by.as_ref()),
                    text_flag("invalidated_on", invalidated_on.as_ref()),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            KnowledgeFacetEdit::Decision {
                ref target,
                ref context,
                ref choice,
                ref alternatives,
                ref rationale,
                ref consequences,
                ref decided_by,
                ref decided_on,
            } => (
                RecordKind::Decision,
                target,
                [
                    text_flag("context", context.as_ref()),
                    text_flag("choice", choice.as_ref()),
                    list_flag("alternatives", alternatives.as_ref()),
                    text_flag("rationale", rationale.as_ref()),
                    list_flag("consequences", consequences.as_ref()),
                    text_flag("decided_by", decided_by.as_ref()),
                    text_flag("decided_on", decided_on.as_ref()),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            KnowledgeFacetEdit::Question {
                ref target,
                ref question,
                ref why_matters,
                ref answer,
                ref answered_by,
                ref answered_on,
            } => (
                RecordKind::Question,
                target,
                [
                    text_flag("question", question.as_ref()),
                    text_flag("why_matters", why_matters.as_ref()),
                    text_flag("answer", answer.as_ref()),
                    text_flag("answered_by", answered_by.as_ref()),
                    text_flag("answered_on", answered_on.as_ref()),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            KnowledgeFacetEdit::Constraint {
                ref target,
                ref statement,
                ref source,
                ref applies_to,
                ref waiver_reason,
                ref waived_by,
                ref waived_on,
            } => (
                RecordKind::Constraint,
                target,
                [
                    text_flag("statement", statement.as_ref()),
                    text_flag("source", source.as_ref()),
                    list_flag("applies_to", applies_to.as_ref()),
                    text_flag("waiver_reason", waiver_reason.as_ref()),
                    text_flag("waived_by", waived_by.as_ref()),
                    text_flag("waived_on", waived_on.as_ref()),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            KnowledgeFacetEdit::Evidence {
                ref target,
                ref datum,
                ref provenance,
                ref confidence,
            } => (
                RecordKind::Evidence,
                target,
                [
                    text_flag("datum", datum.as_ref()),
                    text_flag("provenance", provenance.as_ref()),
                    text_flag("confidence", confidence.as_ref()),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            KnowledgeFacetEdit::Hypothesis {
                ref target,
                ref proposition,
                ref predicts,
            } => (
                RecordKind::Hypothesis,
                target,
                [
                    text_flag("proposition", proposition.as_ref()),
                    text_flag("predicts", predicts.as_ref()),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            // No field flags to map: the run shell refuses on the kind alone.
            KnowledgeFacetEdit::Concept { ref target } => (RecordKind::Concept, target, Vec::new()),
        }
    }
}

pub(crate) fn dispatch(cmd: KnowledgeCommand, color: bool) -> anyhow::Result<()> {
    match cmd {
        KnowledgeCommand::New {
            kind,
            title,
            slug,
            path,
        } => run_new(path, kind, title, slug),
        KnowledgeCommand::List { list, path } => run_list(path, list.into_list_args(color)),
        KnowledgeCommand::Show { common } => {
            let format = common.format();
            run_show(common.path, &common.id, format)
        }
        KnowledgeCommand::Inspect { common } => {
            let format = common.format();
            run_inspect(common.path, &common.id, format)
        }
        // The kind-dispatched tier first: a subverb in the slot means the
        // positional `id` was never filled (D4).
        KnowledgeCommand::Edit {
            facet: Some(sub), ..
        } => {
            let (kind, target, raws) = sub.raw_edits();
            run_facet_edit(
                target.path.clone(),
                kind,
                &target.id,
                &raws,
                &mut io::stdout(),
            )
        }
        KnowledgeCommand::Edit {
            id,
            title,
            tags,
            body,
            body_mode,
            path,
            ..
        } => run_edit(
            path,
            &id.ok_or_else(|| anyhow::anyhow!("`knowledge edit` requires a record reference"))?,
            &EditFields {
                title: title.as_deref(),
                tags: &tags,
                body: body.as_deref(),
                body_mode: body_mode.as_deref(),
            },
            &mut io::stdout(),
        ),
        KnowledgeCommand::Status { id, state, path } => run_status(path, &id, &state, color),
        KnowledgeCommand::Settle(args) => run_settle(&args, color, &mut io::stdout()),
        KnowledgeCommand::Paths {
            refs,
            toml,
            md,
            entity,
            single,
            path,
        } => run_paths(
            path,
            &refs,
            &crate::paths::PathSelection {
                toml,
                md,
                entity,
                single,
            },
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::Meta;
    use std::collections::BTreeSet;
    use std::path::Path;

    /// P4 canary: the resolve_ref error message lists record kind prefixes from the
    /// RecordKind vocab (not a hand-spelled literal). When a 7th kind is added in
    /// PHASE-02, this test must be updated to match the new vocab.
    #[test]
    fn resolve_ref_error_lists_prefixes_from_vocab() {
        let msg = record_prefix_list_slash();
        assert_eq!(
            msg, "ASM/DEC/QUE/CON/EVD/HYP/CPT",
            "P4: resolve_ref prefix list must be built from RecordKind vocab"
        );
    }

    fn ctx_for(kind: RecordKind) -> ScaffoldCtx<'static> {
        let canonical: &'static str = match kind {
            RecordKind::Assumption => "ASM-003",
            RecordKind::Decision => "DEC-003",
            RecordKind::Question => "QUE-003",
            RecordKind::Constraint => "CON-003",
            RecordKind::Evidence => "EVD-003",
            RecordKind::Hypothesis => "HYP-003",
            RecordKind::Concept => "CPT-003",
        };
        ScaffoldCtx {
            id: 3,
            canonical,
            slug: "token-expiry",
            title: "Token expiry",
            date: "2026-06-08",
        }
    }

    // --- the discriminator helpers ---

    #[test]
    fn record_kind_from_prefix_round_trips_each_kind() {
        for kind in RecordKind::ALL {
            assert_eq!(RecordKind::from_prefix(kind.prefix()), Some(kind));
        }
        assert_eq!(RecordKind::from_prefix("REQ"), None);
        let prefixes: BTreeSet<&str> = RecordKind::ALL.iter().map(|k| k.prefix()).collect();
        assert_eq!(prefixes.len(), 7, "the seven prefixes are distinct");
    }

    #[test]
    fn canonical_id_uses_the_kind_prefix() {
        assert_eq!(RecordKind::Assumption.canonical_id(7), "ASM-007");
        assert_eq!(RecordKind::Decision.canonical_id(12), "DEC-012");
    }

    // --- VT-4: per-kind status known-set + seed-status anti-drift (F-A2) ---

    #[test]
    fn default_status_is_the_first_vocab_element_per_kind() {
        assert_eq!(RecordKind::Assumption.default_status(), "held");
        assert_eq!(RecordKind::Decision.default_status(), "proposed");
        assert_eq!(RecordKind::Question.default_status(), "open");
        assert_eq!(RecordKind::Constraint.default_status(), "active");
        assert_eq!(RecordKind::Evidence.default_status(), "captured");
        assert_eq!(RecordKind::Hypothesis.default_status(), "proposed");
        // the seed is exactly statuses(kind)[0] — one source, never a second copy.
        for kind in RecordKind::ALL {
            assert_eq!(Some(kind.default_status()), statuses(kind).first().copied());
        }
    }

    #[test]
    fn status_vocabularies_are_the_expected_known_sets() {
        assert_eq!(
            statuses(RecordKind::Assumption),
            ["held", "testing", "validated", "invalidated", "obsolete"]
        );
        assert_eq!(
            statuses(RecordKind::Decision),
            ["proposed", "accepted", "rejected", "superseded"]
        );
        assert_eq!(
            statuses(RecordKind::Question),
            ["open", "answered", "obsolete"]
        );
        assert_eq!(
            statuses(RecordKind::Constraint),
            ["active", "waived", "superseded", "retired"]
        );
        assert_eq!(
            statuses(RecordKind::Evidence),
            [
                "captured",
                "disputed",
                "confirmed",
                "retracted",
                "superseded"
            ]
        );
        assert_eq!(
            statuses(RecordKind::Hypothesis),
            ["proposed", "confirmed", "refuted"]
        );
    }

    #[test]
    fn hide_set_is_a_subset_of_the_vocab_and_excludes_the_seed() {
        for kind in RecordKind::ALL {
            let vocab: BTreeSet<&str> = statuses(kind).iter().copied().collect();
            for h in hidden(kind) {
                assert!(vocab.contains(h), "{kind:?}: hidden `{h}` is in-vocab");
                assert!(
                    !is_hidden(kind, kind.default_status()),
                    "{kind:?}: the seed is never hidden"
                );
            }
        }
        // F-A5 precursor: `accepted` (a live decision) is list-visible.
        assert!(!is_hidden(RecordKind::Decision, "accepted"));
        assert!(is_hidden(RecordKind::Decision, "superseded"));
    }

    // --- VT-1/VT-2/VT-3/VT-4: per-kind terminal predicate (D2, SL-097) ---

    #[test]
    fn is_terminal_returns_correct_per_kind() {
        // Assumption (VT-1)
        assert!(!RecordKind::Assumption.is_terminal("held"));
        assert!(!RecordKind::Assumption.is_terminal("testing"));
        assert!(RecordKind::Assumption.is_terminal("validated"));
        assert!(RecordKind::Assumption.is_terminal("invalidated"));
        assert!(RecordKind::Assumption.is_terminal("obsolete"));
        // Decision (VT-2)
        assert!(!RecordKind::Decision.is_terminal("proposed"));
        assert!(RecordKind::Decision.is_terminal("accepted"));
        assert!(RecordKind::Decision.is_terminal("rejected"));
        assert!(RecordKind::Decision.is_terminal("superseded"));
        // Question (VT-3)
        assert!(!RecordKind::Question.is_terminal("open"));
        assert!(RecordKind::Question.is_terminal("answered"));
        assert!(RecordKind::Question.is_terminal("obsolete"));
        // Constraint (VT-4)
        assert!(!RecordKind::Constraint.is_terminal("active"));
        assert!(RecordKind::Constraint.is_terminal("waived"));
        assert!(RecordKind::Constraint.is_terminal("superseded"));
        assert!(RecordKind::Constraint.is_terminal("retired"));
        // Evidence (VT-5)
        assert!(!RecordKind::Evidence.is_terminal("captured"));
        assert!(!RecordKind::Evidence.is_terminal("disputed"));
        assert!(!RecordKind::Evidence.is_terminal("confirmed"));
        assert!(RecordKind::Evidence.is_terminal("retracted"));
        assert!(RecordKind::Evidence.is_terminal("superseded"));
        // Hypothesis (VT-6)
        assert!(!RecordKind::Hypothesis.is_terminal("proposed"));
        assert!(RecordKind::Hypothesis.is_terminal("confirmed"));
        assert!(RecordKind::Hypothesis.is_terminal("refuted"));
    }

    #[test]
    fn terminal_set_is_subset_of_the_vocab_and_excludes_the_seed() {
        for kind in RecordKind::ALL {
            let vocab: BTreeSet<&str> = statuses(kind).iter().copied().collect();
            for t in terminal(kind) {
                assert!(vocab.contains(t), "{kind:?}: terminal `{t}` is in-vocab");
            }
            assert!(
                !kind.is_terminal(kind.default_status()),
                "{kind:?}: the seed is never terminal"
            );
        }
        // `accepted` is terminal (D2) but not hidden (F-A5 precursor).
        assert!(RecordKind::Decision.is_terminal("accepted"));
        assert!(!is_hidden(RecordKind::Decision, "accepted"));
    }

    // --- VT-3: four facet-enum drift canaries (variant set == known-set) ---

    #[test]
    fn confidence_known_set_matches_variants() {
        use clap::ValueEnum;
        let variants: BTreeSet<&str> = Confidence::value_variants()
            .iter()
            .map(|v| v.as_str())
            .collect();
        let known: BTreeSet<&str> = Confidence::KNOWN.iter().copied().collect();
        assert_eq!(variants, known);
    }

    #[test]
    fn basis_known_set_matches_variants() {
        use clap::ValueEnum;
        let variants: BTreeSet<&str> = Basis::value_variants().iter().map(|v| v.as_str()).collect();
        let known: BTreeSet<&str> = Basis::KNOWN.iter().copied().collect();
        assert_eq!(variants, known);
    }

    #[test]
    fn constraint_source_known_set_matches_variants() {
        use clap::ValueEnum;
        let variants: BTreeSet<&str> = ConstraintSource::value_variants()
            .iter()
            .map(|v| v.as_str())
            .collect();
        let known: BTreeSet<&str> = ConstraintSource::KNOWN.iter().copied().collect();
        assert_eq!(variants, known);
    }

    #[test]
    fn provenance_known_set_matches_variants() {
        use clap::ValueEnum;
        let variants: BTreeSet<&str> = Provenance::value_variants()
            .iter()
            .map(|v| v.as_str())
            .collect();
        let known: BTreeSet<&str> = Provenance::KNOWN.iter().copied().collect();
        assert_eq!(variants, known);
    }

    // --- VT-2: the "" / [] -> absent optional seam, per kind ---

    #[test]
    fn seeded_facet_maps_empty_to_absent_per_kind() {
        for kind in RecordKind::ALL {
            let seed = render_record_toml_seed(kind, 1, "s", "T", "2026-06-08").unwrap();
            let record = validate(toml::from_str::<RawRecordToml>(&seed).unwrap()).unwrap();
            // the seeded status is the kind's default (F-A2 — template literal == default_status).
            assert_eq!(
                record.status,
                kind.default_status(),
                "{kind:?}: seeded status"
            );
            // evidence lists default empty.
            assert!(record.evidence.supports.is_empty());
            assert!(record.evidence.contradicts.is_empty());
            assert!(record.evidence.notes.is_empty());
            // every optional facet field maps "" / [] -> absent.
            match &record.facet {
                RecordFacet::Assumption(f) => {
                    assert_eq!(
                        f,
                        &AssumptionFacet::default(),
                        "{kind:?}: empty facet absent"
                    );
                }
                RecordFacet::Decision(f) => {
                    assert_eq!(f, &DecisionFacet::default());
                }
                RecordFacet::Question(f) => {
                    assert_eq!(f, &QuestionFacet::default());
                }
                RecordFacet::Constraint(f) => {
                    assert_eq!(f, &ConstraintFacet::default());
                }
                RecordFacet::Evidence(f) => {
                    assert_eq!(f, &EvidenceFacet::default());
                }
                RecordFacet::Hypothesis(f) => {
                    assert_eq!(f, &HypothesisFacet::default());
                }
                RecordFacet::Concept(f) => {
                    assert_eq!(f, &ConceptFacet::default());
                }
            }
        }
    }

    #[test]
    fn non_empty_facet_enums_parse_to_their_variants() {
        let assessed = "\
id = 1
slug = \"a\"
title = \"A\"
record_kind = \"assumption\"
status = \"testing\"
created = \"2026-06-08\"
updated = \"2026-06-08\"
tags = []

[facet]
claim = \"tokens expire in 1h\"
confidence = \"high\"
basis = \"observation\"
validation_plan = \"probe the IdP\"
validated_by = \"\"
validated_on = \"\"
invalidated_by = \"\"
invalidated_on = \"\"

[evidence]
supports = [\"DEC-005-C\"]
contradicts = []
notes = [\"see the audit\"]
";
        let record = validate(toml::from_str::<RawRecordToml>(assessed).unwrap()).unwrap();
        match record.facet {
            RecordFacet::Assumption(f) => {
                assert_eq!(f.claim.as_deref(), Some("tokens expire in 1h"));
                assert_eq!(f.confidence, Some(Confidence::High));
                assert_eq!(f.basis, Some(Basis::Observation));
                assert_eq!(f.validation_plan.as_deref(), Some("probe the IdP"));
                assert_eq!(f.validated_by, None);
            }
            _ => panic!("expected an assumption facet"),
        }
        assert_eq!(record.evidence.supports, vec!["DEC-005-C"]);
        assert_eq!(record.evidence.notes, vec!["see the audit"]);
    }

    #[test]
    fn validate_errors_on_an_unknown_facet_enum_token() {
        let body = "\
id = 1
slug = \"a\"
title = \"A\"
record_kind = \"assumption\"
status = \"held\"
created = \"2026-06-08\"
updated = \"2026-06-08\"
tags = []

[facet]
confidence = \"bogus\"
";
        let raw: RawRecordToml = toml::from_str(body).unwrap();
        assert!(
            validate(raw).is_err(),
            "an unknown confidence token is rejected"
        );
    }

    // --- VT-1: per-kind byte-stable round-trip (facet + evidence) ---

    /// A fully-populated record-NNN.toml per kind. Round-trips toml -> struct -> toml
    /// byte-stable: the hand-emit (`render_record_toml`) reproduces the on-disk
    /// layout exactly (F1 order, every field present, lists populated).
    fn populated_fixture(kind: RecordKind) -> String {
        let head = format!(
            "schema = \"{SCHEMA_KNOWLEDGE}\"\nversion = 1\n\nid = 7\nslug = \"token-expiry\"\ntitle = \"Token expiry\"\nrecord_kind = \"{}\"\nstatus = {}\ncreated = \"2026-06-08\"\nupdated = \"2026-06-09\"\ntags = [\"auth\", \"security\"]\n",
            kind.as_str(),
            toml_string(kind.default_status()),
        );
        let facet = match kind {
            RecordKind::Assumption => {
                "\n[facet]\nclaim = \"tokens expire in 1h\"\nconfidence = \"high\"\nbasis = \"observation\"\nvalidation_plan = \"probe the IdP\"\nvalidated_by = \"david\"\nvalidated_on = \"2026-06-09\"\ninvalidated_by = \"\"\ninvalidated_on = \"\"\n"
            }
            RecordKind::Decision => {
                "\n[facet]\ncontext = \"the import seam\"\nchoice = \"git cherry\"\nalternatives = [\"--merged\", \"delta-emptiness\"]\nrationale = \"patch-id is sound\"\nconsequences = [\"slower scan\", \"correct\"]\ndecided_by = \"david\"\ndecided_on = \"2026-06-09\"\n"
            }
            RecordKind::Question => {
                "\n[facet]\nquestion = \"do we re-anchor B?\"\nwhy_matters = \"the delta corrupts otherwise\"\nanswer = \"yes, on a disjointness proof\"\nanswered_by = \"david\"\nanswered_on = \"2026-06-09\"\n"
            }
            RecordKind::Constraint => {
                "\n[facet]\nstatement = \"no disk in the pure layer\"\nsource = \"canon\"\napplies_to = [\"src/knowledge.rs\", \"src/backlog.rs\"]\nwaiver_reason = \"\"\nwaived_by = \"\"\nwaived_on = \"\"\n"
            }
            RecordKind::Evidence => {
                "\n[facet]\ndatum = \"the IdP returns 401 after 1h\"\nprovenance = \"experiment\"\nconfidence = \"high\"\n"
            }
            RecordKind::Hypothesis => {
                "\n[facet]\nproposition = \"token TTL is 3600s\"\npredicts = \"requests after 3601s get 401\"\n"
            }
            RecordKind::Concept => "\n[facet]\n",
        };
        let evidence = "\n[evidence]\nsupports = [\"ADR-001\"]\ncontradicts = []\nnotes = [\"see §5\", \"and §9\"]\n";
        format!("{head}{facet}{evidence}")
    }

    #[test]
    fn populated_record_round_trips_byte_stable_per_kind() {
        for kind in RecordKind::ALL {
            let original = populated_fixture(kind);
            let record = validate(toml::from_str::<RawRecordToml>(&original).unwrap()).unwrap();
            let rendered = render_record_toml(&record);
            assert_eq!(
                rendered, original,
                "{kind:?}: toml -> struct -> toml must be byte-stable"
            );
            // and the struct survives a second parse identically (idempotence).
            let reparsed = validate(toml::from_str::<RawRecordToml>(&rendered).unwrap()).unwrap();
            assert_eq!(
                reparsed, record,
                "{kind:?}: struct stable across the round-trip"
            );
        }
    }

    #[test]
    fn populated_record_round_trips_into_shared_meta() {
        let original = populated_fixture(RecordKind::Decision);
        let meta: Meta = toml::from_str(&original).unwrap();
        assert_eq!(
            meta,
            Meta {
                id: 7,
                slug: "token-expiry".to_string(),
                title: "Token expiry".to_string(),
                status: "proposed".to_string(),
                tags: vec!["auth".to_string(), "security".to_string()],
            }
        );
    }

    // --- VT-5: scaffold materialises 2 files + symlink, F1 ordering pinned ---

    #[test]
    fn record_scaffold_lays_out_toml_md_symlink_per_kind() {
        for kind in RecordKind::ALL {
            let ctx = ctx_for(kind);
            let fileset = record_scaffold(kind, &ctx).unwrap();
            assert_eq!(fileset.len(), 3, "{kind:?}: toml + md + symlink");

            let toml_body = match &fileset[0] {
                Artifact::File { rel_path, body } => {
                    assert_eq!(rel_path, Path::new("003/record-003.toml"));
                    body
                }
                Artifact::Symlink { .. } => panic!("first artifact is the toml"),
            };
            // the stored discriminator and the seeded default status.
            assert!(toml_body.contains(&format!("record_kind = \"{}\"", kind.as_str())));
            assert!(
                toml_body.contains(&format!("status = \"{}\"", kind.default_status())),
                "{kind:?}: scaffolded status == default_status (F-A2)"
            );
            // F1 on-disk order: meta -> [facet] -> [evidence] -> [relationships].
            let facet_at = toml_body.find("[facet]").expect("a [facet] block");
            let evidence_at = toml_body.find("[evidence]").expect("an [evidence] block");
            let tags_at = toml_body.find("tags = []").expect("seeded tags");
            let relationships_at = toml_body
                .find("[relationships]")
                .expect("a [relationships] block");
            assert!(tags_at < facet_at, "{kind:?}: meta before [facet]");
            assert!(
                facet_at < evidence_at,
                "{kind:?}: [facet] before [evidence]"
            );
            assert!(
                evidence_at < relationships_at,
                "{kind:?}: [evidence] before [relationships]"
            );
            assert!(
                !toml_body.contains("[[relation]]"),
                "{kind:?}: Slice A seeds no [[relation]] block"
            );
            assert!(
                toml_body.contains("supersedes    = []"),
                "{kind:?}: seeded supersedes"
            );
            assert!(
                toml_body.contains("superseded_by = []"),
                "{kind:?}: seeded superseded_by"
            );
            assert!(
                !toml_body.contains("{{"),
                "{kind:?}: no token survives render"
            );

            // the md carries the canonical ref; the symlink is the NNN-slug alias.
            assert!(matches!(
                &fileset[1],
                Artifact::File { rel_path, body }
                if rel_path == Path::new("003/record-003.md")
                    && body.contains(&format!("{}: Token expiry", ctx.canonical))
            ));
            assert!(matches!(
                &fileset[2],
                Artifact::Symlink { rel_path, target }
                if rel_path == Path::new("003-token-expiry") && target == "003"
            ));
        }
    }

    #[test]
    fn scaffold_escapes_hostile_title_and_slug() {
        let title = crate::tomlfmt::HOSTILE_TITLE;
        let slug = crate::tomlfmt::HOSTILE_SLUG;
        let body =
            render_record_toml_seed(RecordKind::Assumption, 7, slug, title, "2026-06-08").unwrap();
        let parsed: Meta = toml::from_str(&body).unwrap();
        assert_eq!(parsed.slug, slug);
        assert_eq!(parsed.title, title);
    }

    #[test]
    fn render_escapes_hostile_facet_values() {
        // a populated record carrying a quoted-literal breaker in a facet text field
        // round-trips through the hand-emit without breaking the document.
        let body = "\
id = 1
slug = \"s\"
title = \"T\"
record_kind = \"decision\"
status = \"proposed\"
created = \"2026-06-08\"
updated = \"2026-06-08\"
tags = []

[facet]
context = \"a\\\"b\"
choice = \"\"
alternatives = [\"x\\\"y\"]
rationale = \"\"
consequences = []
decided_by = \"\"
decided_on = \"\"

[evidence]
supports = []
contradicts = []
notes = []
";
        let record = validate(toml::from_str::<RawRecordToml>(body).unwrap()).unwrap();
        let rendered = render_record_toml(&record);
        // the rendered text re-parses to the same struct (escaping survived).
        let reparsed = validate(toml::from_str::<RawRecordToml>(&rendered).unwrap()).unwrap();
        assert_eq!(reparsed, record);
    }

    // --- VT-6: tier1 relation edges via read_record (SL-096 PHASE-01) ---

    fn seed_record(root: &Path, kind: RecordKind, id: u32, body: &str) {
        let name = format!("{id:03}");
        let dir = root.join(kind.kind().dir).join(&name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("record-{name}.toml")), body).unwrap();
        std::fs::write(
            dir.join(format!("record-{name}.md")),
            format!("# {}: Test\n", kind.canonical_id(id)),
        )
        .unwrap();
    }

    /// SL-266 PHASE-03: a cited record's title reads as present, absent, or an
    /// error carrying its cause — the three the tree renders differently.
    #[test]
    fn record_title_tells_found_absent_and_unreadable_apart() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let valid = render_record_toml_seed(
            RecordKind::Question,
            2,
            "which-store",
            "Which store?",
            "2026-01-01",
        )
        .unwrap();
        seed_record(root, RecordKind::Question, 2, &valid);
        seed_record(root, RecordKind::Decision, 3, "title = [\n");
        // RV-392 F-3: a title alone is not a record — the canonical read's
        // required fields are missing, so the title must not read as found.
        seed_record(root, RecordKind::Decision, 4, "title = \"Looks valid\"\n");

        assert_eq!(
            record_title(root, "QUE-002").unwrap().as_deref(),
            Some("Which store?")
        );
        assert_eq!(record_title(root, "DEC-009").unwrap(), None);
        assert!(record_title(root, "DEC-003").is_err());
        assert!(record_title(root, "DEC-004").is_err());
        assert!(record_title(root, "not-a-ref").is_err());
    }

    #[test]
    fn record_without_relation_block_has_empty_tier1() {
        let root = std::env::temp_dir().join("doctrine-sl096-pt1-empty");
        let _ = std::fs::remove_dir_all(&root);
        let record = format!(
            "\
schema = \"{SCHEMA_KNOWLEDGE}\"
version = 1

id = 1
slug = \"test\"
title = \"Test\"
record_kind = \"assumption\"
status = \"held\"
created = \"2026-06-08\"
updated = \"2026-06-08\"
tags = []

[facet]

[evidence]
supports = []
contradicts = []
notes = []
"
        );
        seed_record(&root, RecordKind::Assumption, 1, &record);
        let r = read_record(&root, RecordKind::Assumption, 1).unwrap();
        assert!(r.tier1.is_empty(), "no [[relation]] block → empty tier1");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn record_with_authored_relation_rows_populates_tier1() {
        let root = std::env::temp_dir().join("doctrine-sl096-pt1-auth");
        let _ = std::fs::remove_dir_all(&root);
        let record = format!(
            "\
schema = \"{SCHEMA_KNOWLEDGE}\"
version = 1

id = 1
slug = \"test\"
title = \"Test\"
record_kind = \"assumption\"
status = \"held\"
created = \"2026-06-08\"
updated = \"2026-06-08\"
tags = []

[facet]

[evidence]
supports = []
contradicts = []
notes = []

[[relation]]
label = \"shapes\"
target = \"SL-001\"

[[relation]]
label = \"spawns\"
target = \"ISS-001\"

[[relation]]
label = \"governed_by\"
target = \"ADR-001\"
"
        );
        seed_record(&root, RecordKind::Assumption, 1, &record);
        let r = read_record(&root, RecordKind::Assumption, 1).unwrap();
        assert_eq!(r.tier1.len(), 3);
        assert_eq!(r.tier1[0].label, crate::relation::RelationLabel::Shapes);
        assert_eq!(r.tier1[0].target, "SL-001");
        assert_eq!(r.tier1[1].label, crate::relation::RelationLabel::Spawns);
        assert_eq!(r.tier1[1].target, "ISS-001");
        assert_eq!(r.tier1[2].label, crate::relation::RelationLabel::GovernedBy);
        assert_eq!(r.tier1[2].target, "ADR-001");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn record_with_illegal_label_excludes_illegal_from_tier1() {
        let root = std::env::temp_dir().join("doctrine-sl096-pt1-illegal");
        let _ = std::fs::remove_dir_all(&root);
        let record = format!(
            "\
schema = \"{SCHEMA_KNOWLEDGE}\"
version = 1

id = 1
slug = \"test\"
title = \"Test\"
record_kind = \"assumption\"
status = \"held\"
created = \"2026-06-08\"
updated = \"2026-06-08\"
tags = []

[facet]

[evidence]
supports = []
contradicts = []
notes = []

[[relation]]
label = \"supersedes\"
target = \"SL-001\"

[[relation]]
label = \"shapes\"
target = \"PRD-001\"
"
        );
        seed_record(&root, RecordKind::Assumption, 1, &record);
        let r = read_record(&root, RecordKind::Assumption, 1).unwrap();
        assert_eq!(
            r.tier1.len(),
            2,
            "supersedes now has a RECORD rule (LifecycleOnly), shapes is Writable — both in tier1"
        );
        assert_eq!(r.tier1[0].label, crate::relation::RelationLabel::Supersedes);
        assert_eq!(r.tier1[0].target, "SL-001");
        assert_eq!(r.tier1[1].label, crate::relation::RelationLabel::Shapes);
        assert_eq!(r.tier1[1].target, "PRD-001");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn record_with_unknown_label_excludes_unknown_from_tier1() {
        let root = std::env::temp_dir().join("doctrine-sl096-pt1-unknown");
        let _ = std::fs::remove_dir_all(&root);
        let record = format!(
            "\
schema = \"{SCHEMA_KNOWLEDGE}\"
version = 1

id = 1
slug = \"test\"
title = \"Test\"
record_kind = \"assumption\"
status = \"held\"
created = \"2026-06-08\"
updated = \"2026-06-08\"
tags = []

[facet]

[evidence]
supports = []
contradicts = []
notes = []

[[relation]]
label = \"nonsense\"
target = \"X\"

[[relation]]
label = \"governed_by\"
target = \"ADR-001\"
"
        );
        seed_record(&root, RecordKind::Assumption, 1, &record);
        let r = read_record(&root, RecordKind::Assumption, 1).unwrap();
        assert_eq!(
            r.tier1.len(),
            1,
            "unknown nonsense label excluded, governed_by survives"
        );
        assert_eq!(r.tier1[0].label, crate::relation::RelationLabel::GovernedBy);
        assert_eq!(r.tier1[0].target, "ADR-001");
        let _ = std::fs::remove_dir_all(&root);
    }

    // --- PHASE-04 paths verb golden tests ---

    /// Scaffold one knowledge record entity dir with identity files + optional extras.
    fn record_fixture(root: &Path, kind: RecordKind, id: u32, extra: &[&str]) {
        let name = format!("{id:03}");
        let dir = root.join(kind.kind().dir).join(&name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{RECORD_STEM}-{name}.toml")), "toml").unwrap();
        std::fs::write(dir.join(format!("{RECORD_STEM}-{name}.md")), "md").unwrap();
        for e in extra {
            std::fs::write(dir.join(e), e).unwrap();
        }
    }

    #[test]
    fn paths_full_shows_toml_md_and_extras_in_canonical_order() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        record_fixture(root, RecordKind::Assumption, 1, &["notes.md", "z.log"]);
        let sel = crate::paths::PathSelection {
            toml: false,
            md: false,
            entity: false,
            single: false,
        };
        let entity_dir = root.join(RecordKind::Assumption.kind().dir).join("001");
        let identity_toml = entity_dir.join("record-001.toml");
        let identity_md = entity_dir.join("record-001.md");
        let set =
            crate::paths::scan_entity_dir(&entity_dir, &identity_toml, Some(&identity_md), root)
                .unwrap();
        let lines = crate::paths::select_paths(&set, &sel).unwrap();
        let output = lines.join("\n");
        assert!(output.contains(".doctrine/knowledge/assumption/001/record-001.toml"));
        assert!(output.contains(".doctrine/knowledge/assumption/001/record-001.md"));
        assert!(output.contains(".doctrine/knowledge/assumption/001/notes.md"));
        assert!(output.contains(".doctrine/knowledge/assumption/001/z.log"));
    }

    #[test]
    fn paths_single_truncates_to_first() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        record_fixture(root, RecordKind::Decision, 1, &["notes.md"]);
        let sel = crate::paths::PathSelection {
            toml: false,
            md: false,
            entity: false,
            single: true,
        };
        let entity_dir = root.join(RecordKind::Decision.kind().dir).join("001");
        let identity_toml = entity_dir.join("record-001.toml");
        let identity_md = entity_dir.join("record-001.md");
        let set =
            crate::paths::scan_entity_dir(&entity_dir, &identity_toml, Some(&identity_md), root)
                .unwrap();
        let lines = crate::paths::select_paths(&set, &sel).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0], ".doctrine/knowledge/decision/001/record-001.toml");
    }

    #[test]
    fn paths_toml_only() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        record_fixture(root, RecordKind::Question, 2, &["notes.md"]);
        let sel = crate::paths::PathSelection {
            toml: true,
            md: false,
            entity: false,
            single: false,
        };
        let entity_dir = root.join(RecordKind::Question.kind().dir).join("002");
        let identity_toml = entity_dir.join("record-002.toml");
        let identity_md = entity_dir.join("record-002.md");
        let set =
            crate::paths::scan_entity_dir(&entity_dir, &identity_toml, Some(&identity_md), root)
                .unwrap();
        let lines = crate::paths::select_paths(&set, &sel).unwrap();
        assert_eq!(
            lines,
            vec![".doctrine/knowledge/question/002/record-002.toml"]
        );
    }

    #[test]
    fn paths_md_only() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        record_fixture(root, RecordKind::Constraint, 3, &[]);
        let sel = crate::paths::PathSelection {
            toml: false,
            md: true,
            entity: false,
            single: false,
        };
        let entity_dir = root.join(RecordKind::Constraint.kind().dir).join("003");
        let identity_toml = entity_dir.join("record-003.toml");
        let identity_md = entity_dir.join("record-003.md");
        let set =
            crate::paths::scan_entity_dir(&entity_dir, &identity_toml, Some(&identity_md), root)
                .unwrap();
        let lines = crate::paths::select_paths(&set, &sel).unwrap();
        assert_eq!(
            lines,
            vec![".doctrine/knowledge/constraint/003/record-003.md"]
        );
    }

    #[test]
    fn paths_entity_gives_toml_and_md() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        record_fixture(root, RecordKind::Assumption, 4, &["extra.txt"]);
        let sel = crate::paths::PathSelection {
            toml: false,
            md: false,
            entity: true,
            single: false,
        };
        let entity_dir = root.join(RecordKind::Assumption.kind().dir).join("004");
        let identity_toml = entity_dir.join("record-004.toml");
        let identity_md = entity_dir.join("record-004.md");
        let set =
            crate::paths::scan_entity_dir(&entity_dir, &identity_toml, Some(&identity_md), root)
                .unwrap();
        let lines = crate::paths::select_paths(&set, &sel).unwrap();
        assert_eq!(
            lines,
            vec![
                ".doctrine/knowledge/assumption/004/record-004.toml",
                ".doctrine/knowledge/assumption/004/record-004.md"
            ]
        );
    }

    #[test]
    fn paths_invalid_ref_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        record_fixture(root, RecordKind::Assumption, 1, &[]);
        let (_, id) = resolve_ref("ASM-99999").unwrap();
        let entity_dir = root
            .join(RecordKind::Assumption.kind().dir)
            .join(format!("{id:03}"));
        let identity_toml = entity_dir.join(format!("record-{id:03}.toml"));
        let identity_md = entity_dir.join(format!("record-{id:03}.md"));
        let scan =
            crate::paths::scan_entity_dir(&entity_dir, &identity_toml, Some(&identity_md), root);
        assert!(scan.is_err());
    }

    #[test]
    fn paths_multi_ref_splat_preserves_order() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        record_fixture(root, RecordKind::Assumption, 1, &[]);
        record_fixture(root, RecordKind::Decision, 1, &[]);
        let sel = crate::paths::PathSelection {
            toml: false,
            md: false,
            entity: false,
            single: false,
        };
        let mut all_lines: Vec<String> = Vec::new();
        for (kind, n) in [
            (RecordKind::Assumption, "001"),
            (RecordKind::Decision, "001"),
        ] {
            let entity_dir = root.join(kind.kind().dir).join(n);
            let toml_name = format!("{RECORD_STEM}-{n}.toml");
            let md_name = format!("{RECORD_STEM}-{n}.md");
            let set = crate::paths::scan_entity_dir(
                &entity_dir,
                &entity_dir.join(&toml_name),
                Some(&entity_dir.join(&md_name)),
                root,
            )
            .unwrap();
            all_lines.extend(crate::paths::select_paths(&set, &sel).unwrap());
        }
        assert_eq!(all_lines.len(), 4);
        assert!(all_lines[0].contains("assumption/001/record-001.toml"));
        assert!(all_lines[2].contains("decision/001/record-001.toml"));
    }

    // --- VT-7 (SL-158 D3): estimate round-trip on a record ---
    // `[estimate]` on a knowledge record TOML is silently tolerated by
    // `RawRecordToml` (no `deny_unknown_fields`), so the parse succeeds and
    // `estimate::parse_optional` reads the bounds back clean. The full validate
    // pass ignores the table — table ignored, not rejected.

    #[test]
    fn estimate_roundtrip_on_record() {
        let toml = format!(
            "schema = \"{SCHEMA_KNOWLEDGE}\"\n\
                     version = 1\n\
                     id = 1\n\
                     slug = \"test\"\n\
                     title = \"Test\"\n\
                     record_kind = \"assumption\"\n\
                     status = \"held\"\n\
                     created = \"2026-01-01\"\n\
                     updated = \"2026-01-01\"\n\
                     tags = []\n\
                     [facet]\n\
                     claim = \"x\"\n\
                     [evidence]\n\
                     [estimate]\n\
                     lower = 3.0\n\
                     upper = 3.0\n"
        );
        // parse_entity_toml tolerates the unknown [estimate] table (no deny_unknown_fields).
        let raw: RawRecordToml = crate::dtoml::parse_entity_toml(&toml, "ASM", 1).unwrap();
        assert_eq!(raw.id, 1);
        assert_eq!(raw.record_kind, RecordKind::Assumption);
        assert_eq!(raw.title, "Test");

        // Key-presence check: [estimate] survives with no parse-failure
        // (tolerated by the raw struct via #[serde(flatten)]).
        let full: toml::Table = toml.parse().unwrap();
        assert!(full.contains_key("estimate"), "estimate key present");

        // Full validate is clean — [estimate] is ignored, not rejected.
        let record = validate(raw).unwrap();
        assert_eq!(record.title, "Test");
        assert_eq!(record.record_kind, RecordKind::Assumption);
    }

    // ── `knowledge edit` — the kind-blind tier (SL-249 PHASE-08) ─────────────

    /// A scratch root this module wholly owns. `root::find` returns an explicit
    /// `path` verbatim, so the verb runs against it with no marker file.
    fn edit_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("doctrine-sl249-p08-{name}"));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    /// A facet-BEARING fixture: populated `[facet]` values, `[evidence]`,
    /// `[relationships]`, a `[[relation]]` row and a hand-written comment —
    /// every tier `knowledge edit` must leave byte-identical (EX-3, EX-4).
    ///
    /// `notes` inside `[facet]` is an UNKNOWN sibling (SL-249 PHASE-04): no
    /// `facet_fields` row names it and `RawFacet` does not carry it, so it is
    /// exactly the forward-compatibility case I11 protects — a key a future
    /// schema might add, which today's writer must not eat.
    fn facet_bearing_decision() -> String {
        format!(
            "\
schema = \"{SCHEMA_KNOWLEDGE}\"
version = 1

id = 7
slug = \"test\"
title = \"Original title\"
record_kind = \"decision\"
status = \"proposed\"
created = \"2026-01-01\"
updated = \"2026-01-01\"
tags = [\"seed\"]

[facet]                         # a hand-written comment on the facet header
context      = \"the context\"
choice       = \"the choice\"
alternatives = [\"a\", \"b\"]
rationale    = \"because\"
consequences = [\"c\"]
decided_by   = \"david\"
decided_on   = \"2026-01-01\"
notes        = \"keep me\"

[evidence]
supports    = [\"SL-249\"]
contradicts = []
notes       = [\"a note\"]

[relationships]
supersedes    = [\"DEC-006\"]
superseded_by = []

# a hand-written comment no verb may eat
[[relation]]
label = \"shapes\"
target = \"SL-249\"
"
        )
    }

    /// The other end of the facet spectrum: a concept, whose `[facet]` is empty
    /// BY DESIGN (DEC-172 — a concept's content is its prose). `knowledge edit`
    /// is the whole edit surface such a record has.
    ///
    /// Its `tags` are deliberately UNSORTED — a hand-authored store is allowed
    /// to be, and `apply_tags_set` compares as sets precisely so an idempotent
    /// re-add against one does not spuriously write (R2).
    fn empty_facet_concept() -> String {
        format!(
            "\
schema = \"{SCHEMA_KNOWLEDGE}\"
version = 1

id = 3
slug = \"test\"
title = \"Original title\"
record_kind = \"concept\"
status = \"draft\"
created = \"2026-01-01\"
updated = \"2026-01-01\"
tags = [\"zeta\", \"alpha\"]

[facet]                         # empty by design (DEC-172)

[evidence]
supports    = []
contradicts = []
notes       = [\"a note\"]

[relationships]
supersedes    = []
superseded_by = []

# a hand-written comment no verb may eat
[[relation]]
label = \"shapes\"
target = \"SL-249\"
"
        )
    }

    /// Everything from `[facet]` on — the inert tail this verb never writes.
    /// Compared byte-for-byte, so a lost comment or a re-serialised array fails
    /// the assertion (EX-3: asserted on file bytes, never by reading an error).
    fn inert_tail(text: &str) -> &str {
        let at = text
            .find("\n[facet]")
            .expect("fixture carries a [facet] table");
        text.get(at..).unwrap_or_default()
    }

    fn read_toml_text(root: &Path, kind: RecordKind, id: u32) -> String {
        std::fs::read_to_string(record_toml_path(root, kind, id)).unwrap()
    }

    fn read_md_text(root: &Path, kind: RecordKind, id: u32) -> String {
        std::fs::read_to_string(record_dir(root, kind, id).join(format!("record-{id:03}.md")))
            .unwrap()
    }

    /// VT-1, the facet-bearing end: `knowledge edit DEC-007` round-trips title,
    /// tags and prose, and leaves every other tier byte-identical. The prose
    /// goes out through `write_record_body` → `entity::write_body`; nothing
    /// else in the diff writes an `.md`.
    #[test]
    fn knowledge_edit_round_trips_the_invariant_tier_on_a_decision() {
        let root = edit_root("dec");
        seed_record(&root, RecordKind::Decision, 7, &facet_bearing_decision());
        let before = read_toml_text(&root, RecordKind::Decision, 7);

        let mut out = Vec::new();
        run_edit(
            Some(root.clone()),
            "DEC-007",
            &EditFields {
                title: Some("A new title"),
                tags: &["Alpha".to_string(), "beta".to_string()],
                body: Some("# New prose\n"),
                body_mode: None,
            },
            &mut out,
        )
        .unwrap();

        let after = read_toml_text(&root, RecordKind::Decision, 7);
        assert!(
            after.contains("title = \"A new title\""),
            "title should be set: {after}"
        );
        // Additive merge, stored sorted (D2) — the seeded tag survives, and both
        // new tags are normalised through the single write chokepoint.
        assert!(
            after.contains("tags = [\"alpha\", \"beta\", \"seed\"]"),
            "tags should merge additively and sort: {after}"
        );
        assert!(
            after.contains(&format!("updated = \"{}\"", crate::clock::today())),
            "updated should be stamped once: {after}"
        );
        assert_eq!(
            read_md_text(&root, RecordKind::Decision, 7),
            "# New prose\n"
        );
        assert_eq!(
            inert_tail(&after),
            inert_tail(&before),
            "[facet], [evidence], [relationships], [[relation]] and comments must be byte-identical"
        );
        assert!(
            String::from_utf8(out).unwrap().contains("DEC-007"),
            "the post-state print names the canonical id"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Drive the verb's prose tier alone — no `--title`, no `--tags` — so a
    /// body-only edit's stamping and no-op behaviour is observed in isolation.
    fn edit_body(root: &Path, body: &str, mode: Option<&str>) -> anyhow::Result<()> {
        run_edit(
            Some(root.to_path_buf()),
            "CPT-003",
            &EditFields {
                title: None,
                tags: &[],
                body: Some(body),
                body_mode: mode,
            },
            &mut Vec::new(),
        )
    }

    /// VT-2: `--body-mode`'s vocabulary and semantics are `entity::write_body`'s,
    /// unchanged. `BodyMode::Append` OWNS the separator — its doc comment is the
    /// specification these arms are read off, not recollection. Nothing new is
    /// decided about prose here.
    #[test]
    fn knowledge_edit_body_mode_replace_and_append_match_write_body() {
        let root = edit_root("bodymode");
        seed_record(&root, RecordKind::Concept, 3, &empty_facet_concept());
        let md = record_dir(&root, RecordKind::Concept, 3).join("record-003.md");

        // `replace` overwrites wholesale (and is the default when the flag is absent).
        edit_body(&root, "first\n", Some("replace")).unwrap();
        assert_eq!(std::fs::read_to_string(&md).unwrap(), "first\n");

        // `append` onto a body ending in ONE newline inserts exactly one blank line.
        edit_body(&root, "second\n", Some("append")).unwrap();
        assert_eq!(std::fs::read_to_string(&md).unwrap(), "first\n\nsecond\n");

        // `append` onto a body that ALREADY ends in a blank line does not double it.
        std::fs::write(&md, "para\n\n").unwrap();
        edit_body(&root, "next\n", Some("append")).unwrap();
        assert_eq!(std::fs::read_to_string(&md).unwrap(), "para\n\nnext\n");

        // Vocabulary is normalised (trim + lowercase) and closed — never a
        // silent default.
        edit_body(&root, "tail\n", Some("  APPEND ")).unwrap();
        assert_eq!(
            std::fs::read_to_string(&md).unwrap(),
            "para\n\nnext\n\ntail\n"
        );
        let err = edit_body(&root, "x\n", Some("prepend")).unwrap_err();
        assert!(err.to_string().contains("unknown body mode"), "{err}");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// VT-2's no-op arm, widened to all three concerns (T7): re-stating the
    /// title a record already has, re-adding a tag it already carries, and
    /// re-applying its exact prose writes NOTHING — both tiers hold their bytes
    /// AND their mtime, and `updated` is not re-stamped.
    ///
    /// Three independent changed-flags feed one write decision, so a single
    /// over-eager one would show up here: `dep_seq`'s core no-ops on identity
    /// equality (excluding the derived `updated` stamp from the comparison),
    /// `apply_tags_set` no-ops on SET equality against an unsorted store (R2),
    /// and `entity::write_body` returns `false` without calling `write_atomic`.
    #[test]
    fn knowledge_edit_a_genuine_no_op_writes_nothing_at_all() {
        let root = edit_root("noop");
        seed_record(&root, RecordKind::Concept, 3, &empty_facet_concept());
        let md = record_dir(&root, RecordKind::Concept, 3).join("record-003.md");
        let toml = record_toml_path(&root, RecordKind::Concept, 3);

        let md_before = std::fs::read_to_string(&md).unwrap();
        let toml_before = std::fs::read_to_string(&toml).unwrap();
        let md_mtime = std::fs::metadata(&md).unwrap().modified().unwrap();
        let toml_mtime = std::fs::metadata(&toml).unwrap().modified().unwrap();

        run_edit(
            Some(root.clone()),
            "CPT-003",
            &EditFields {
                title: Some("Original title"),
                tags: &["alpha".to_string()],
                body: Some(&md_before),
                body_mode: Some("replace"),
            },
            &mut Vec::new(),
        )
        .unwrap();

        assert_eq!(std::fs::read_to_string(&md).unwrap(), md_before);
        assert_eq!(std::fs::read_to_string(&toml).unwrap(), toml_before);
        assert!(
            toml_before.contains("updated = \"2026-01-01\""),
            "a no-op must not re-stamp `updated`: {toml_before}"
        );
        assert_eq!(
            std::fs::metadata(&md).unwrap().modified().unwrap(),
            md_mtime
        );
        assert_eq!(
            std::fs::metadata(&toml).unwrap().modified().unwrap(),
            toml_mtime
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// T7 / R1: a BODY-ONLY edit still stamps `updated` — neither TOML core can
    /// see the prose tier, so the shell re-stamps explicitly. Exactly one
    /// `updated` key results, carrying today.
    #[test]
    fn knowledge_edit_body_only_stamps_updated_exactly_once() {
        let root = edit_root("stamp");
        seed_record(&root, RecordKind::Concept, 3, &empty_facet_concept());

        edit_body(&root, "fresh prose\n", None).unwrap();

        let after = read_toml_text(&root, RecordKind::Concept, 3);
        assert!(
            after.contains(&format!("updated = \"{}\"", crate::clock::today())),
            "a body-only edit must stamp `updated`: {after}"
        );
        assert_eq!(
            after.matches("\nupdated = ").count(),
            1,
            "exactly one `updated` key: {after}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// I7: every refusal leaves the corpus byte-identical. Asserted on FILE
    /// BYTES for both tiers, never by inspecting the error — a message is not
    /// evidence that nothing was written.
    #[test]
    fn knowledge_edit_refusals_leave_both_tiers_byte_identical() {
        let root = edit_root("refuse");
        seed_record(&root, RecordKind::Concept, 3, &empty_facet_concept());
        let md = record_dir(&root, RecordKind::Concept, 3).join("record-003.md");
        let toml = record_toml_path(&root, RecordKind::Concept, 3);
        let md_before = std::fs::read_to_string(&md).unwrap();
        let toml_before = std::fs::read_to_string(&toml).unwrap();

        let refuse = |fields: &EditFields<'_>| -> String {
            run_edit(Some(root.clone()), "CPT-003", fields, &mut Vec::new())
                .unwrap_err()
                .to_string()
        };
        let none = EditFields {
            title: None,
            tags: &[],
            body: None,
            body_mode: None,
        };

        // (a) a lone `--body-mode`. The totality guard sits AHEAD of the
        // at-least-one-flag gate, so this says why it is not an edit rather
        // than falling through to the generic message.
        let lone_mode = refuse(&EditFields {
            body_mode: Some("append"),
            ..none
        });
        assert!(
            lone_mode.contains(crate::input::BODY_MODE_REQUIRES_BODY),
            "{lone_mode}"
        );

        // (b) no flags at all.
        let empty = refuse(&none);
        assert!(empty.contains("at least one flag"), "{empty}");

        // (c) a malformed tag — `normalize_tag`'s refusal names the offending
        // token, and is raised before the document is ever opened.
        let bad_tag = refuse(&EditFields {
            tags: &["Good".to_string(), "bad tag!".to_string()],
            ..none
        });
        assert!(bad_tag.contains("bad tag!"), "{bad_tag}");

        // An empty `--title` after trim is refused (memory's posture).
        let blank_title = refuse(&EditFields {
            title: Some("   "),
            ..none
        });
        assert!(blank_title.contains("must not be empty"), "{blank_title}");

        assert_eq!(std::fs::read_to_string(&md).unwrap(), md_before);
        assert_eq!(std::fs::read_to_string(&toml).unwrap(), toml_before);

        // A nonexistent record surfaces a clear not-found — `resolve_ref` does
        // not check existence, the read does.
        let missing = run_edit(
            Some(root.clone()),
            "CPT-099",
            &EditFields {
                title: Some("nope"),
                ..none
            },
            &mut Vec::new(),
        )
        .unwrap_err()
        .to_string();
        assert!(missing.contains("record not found at"), "{missing}");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// VT-2, the stdin arm. `--body -` is resolved by `input::resolve_body`,
    /// which takes `&mut impl Read` precisely so this is assertable without
    /// driving a real pipe — the verb itself hands it `io::stdin()`, exactly as
    /// `memory::run_edit` does, so the injectable seam is the helper.
    #[test]
    fn knowledge_edit_body_dash_reads_stdin_through_the_shared_resolver() {
        let md = "# Definition\n\nTwo  spaces, and a trailing newline.\n";
        let mut cursor = std::io::Cursor::new(md.as_bytes());
        assert_eq!(
            crate::input::resolve_body("-", &mut cursor).unwrap(),
            md,
            "stdin prose must survive unaltered — no size rule, no reflow"
        );
        let mut untouched = std::io::Cursor::new(b"never read".as_slice());
        assert_eq!(
            crate::input::resolve_body("# literal", &mut untouched).unwrap(),
            "# literal"
        );
    }

    /// VT-1, the empty-facet end: a concept carries no facet by design
    /// (DEC-172), so `knowledge edit` reaches everything it has. Same verb, no
    /// kind dispatch — that is EX-5's whole claim.
    #[test]
    fn knowledge_edit_round_trips_the_invariant_tier_on_a_concept() {
        let root = edit_root("cpt");
        seed_record(&root, RecordKind::Concept, 3, &empty_facet_concept());
        let before = read_toml_text(&root, RecordKind::Concept, 3);
        let reference = RecordKind::Concept.canonical_id(3);

        let mut out = Vec::new();
        run_edit(
            Some(root.clone()),
            &reference,
            &EditFields {
                title: Some("A concept, renamed"),
                tags: &["glossary".to_string()],
                body: Some("# Definition\n\nThe prose IS the content.\n"),
                body_mode: None,
            },
            &mut out,
        )
        .unwrap();

        let after = read_toml_text(&root, RecordKind::Concept, 3);
        assert!(after.contains("title = \"A concept, renamed\""), "{after}");
        // Additive merge over an UNSORTED hand-authored store, stored sorted.
        assert!(
            after.contains("tags = [\"alpha\", \"glossary\", \"zeta\"]"),
            "{after}"
        );
        assert_eq!(
            read_md_text(&root, RecordKind::Concept, 3),
            "# Definition\n\nThe prose IS the content.\n"
        );
        assert_eq!(
            inert_tail(&after),
            inert_tail(&before),
            "the empty [facet] header and every inert tier must survive verbatim"
        );
        assert!(
            String::from_utf8(out).unwrap().contains(&reference),
            "the post-state print names the canonical id"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // -----------------------------------------------------------------------
    // The facet field table's three pins (SL-249 PHASE-03, VT-1 / EX-2..EX-4)
    //
    // `facet_fields` is authored by hand — Rust has no reflection over struct
    // fields and DEC-169 refused a proc macro for exactly this. So the table is
    // held honest by three comparisons, none of which restates a field name:
    // I2 (totality, through `RawFacet`'s serde form), I3 (per-kind placement, by
    // differencing `validate_facet`'s retention) and I3b (no row repeats a name).
    // -----------------------------------------------------------------------

    /// The union of every kind's row, as a set of names. A **set**: the rows sum
    /// to 31 slots while the distinct union is 30, because `confidence` is
    /// legitimately owned by both assumption and evidence. Comparing lengths here
    /// would fail by exactly one and look like a missing row.
    /// The date a fixture gives a `Date` row.
    const FIXTURE_DATE: &str = "2026-01-05";

    fn tabled_field_union() -> BTreeSet<&'static str> {
        RecordKind::ALL
            .into_iter()
            .flat_map(|kind| facet_fields(kind).iter().map(|field| field.name))
            .collect()
    }

    /// A TOML value `validate_facet` will accept for one field, derived from the
    /// field's own declared shape (D2). This is what makes the shape column
    /// load-bearing under test: a closed field wrongly declared `Text` yields its
    /// own name, which `optional_enum` refuses, and I3 fails loudly.
    fn shaped_value(field: &FacetFieldRow) -> toml::Value {
        match field.shape {
            FieldShape::Text => toml::Value::String(field.name.to_string()),
            FieldShape::Date => toml::Value::String(FIXTURE_DATE.to_string()),
            FieldShape::List => {
                toml::Value::Array(vec![toml::Value::String(field.name.to_string())])
            }
            FieldShape::Closed(tokens) => toml::Value::String(
                (*tokens.first().expect("a closed shape names its tokens")).to_string(),
            ),
        }
    }

    /// Every field in the union, populated — I3's input, built from the table's
    /// own `(name, shape)` pairs rather than from a restated list.
    fn populated_union() -> toml::Table {
        let mut table = toml::Table::new();
        for kind in RecordKind::ALL {
            for field in facet_fields(kind) {
                table.insert(field.name.to_string(), shaped_value(field));
            }
        }
        table
    }

    fn raw_facet_from(table: &toml::Table) -> RawFacet {
        toml::Value::Table(table.clone())
            .try_into()
            .expect("the populated union deserialises into the kind-blind superset")
    }

    /// `I2` — totality. The table's union is exactly `RawFacet`'s serde key set.
    ///
    /// The oracle is the **serialised** superset, not a hand-written list: a facet
    /// field added to the model and forgotten in the table fails here, and a table
    /// row naming a key no field carries fails equally. DEC-169's
    /// read-through-serde idiom, second application (the first is
    /// `Declaration::WIRE_KEYS`, SL-249 PHASE-02).
    #[test]
    fn the_facet_table_union_holds_exactly_raw_facets_serde_keys() {
        let serialised =
            serde_json::to_value(RawFacet::default()).expect("the raw facet serialises");

        let on_the_wire: BTreeSet<&str> = serialised
            .as_object()
            .expect("the raw facet serialises to an object")
            .keys()
            .map(String::as_str)
            .collect();

        assert_eq!(on_the_wire, tabled_field_union());
    }

    /// `I3` — per-kind placement, as an **equality**.
    ///
    /// For each kind, populate every field in the union and read it back through
    /// the untouched `validate_facet`; a field is *retained* by that kind iff
    /// removing it changes the typed facet. Then assert the retained set equals
    /// the kind's row exactly.
    ///
    /// The oracle is the layer *below* the table
    /// (`mem.pattern.testing.mapping-oracle-lives-below-the-check`):
    /// `validate_facet` does not consult `facet_fields`, so a row handed a field
    /// its kind does not own fails rather than agreeing with itself. Inclusion
    /// would be blind to exactly that case — RV-349 `F-3` round one. Concept is a
    /// case, not an exception: it retains nothing and its row is empty.
    #[test]
    fn each_kinds_row_equals_the_fields_validate_facet_retains() {
        let full_input = populated_union();
        let union = tabled_field_union();

        for kind in RecordKind::ALL {
            let full = validate_facet(kind, raw_facet_from(&full_input))
                .expect("the fully populated union validates for every kind");

            let mut retained: BTreeSet<&str> = BTreeSet::new();
            for name in &union {
                // Removing the key is how a field is un-populated: every
                // `RawFacet` field is `#[serde(default)]`, so an absent key
                // deserialises to `""`/`[]`, which the `"" -> None` seams map to
                // absent. Mutating by name would need a 30-arm match — another
                // restated list.
                let mut minus = full_input.clone();
                minus.remove(*name);
                let without = validate_facet(kind, raw_facet_from(&minus))
                    .expect("a one-field-lighter union still validates");
                if without != full {
                    retained.insert(name);
                }
            }

            let row: BTreeSet<&str> = facet_fields(kind).iter().map(|f| f.name).collect();
            assert_eq!(
                retained,
                row,
                "{}: the fields validate_facet retains must EQUAL its table row",
                kind.as_str()
            );
        }
    }

    /// `T1` — the tier column matches DEC-150's per-kind ruling.
    ///
    /// A **mapping-oracle** test, not an STD-001 breach: the oracle is a
    /// governance ruling (DEC-150's `choice`) external to the code, and a ruling
    /// is the only thing that can convict a mis-tiered row. Restating it here is
    /// the point — a table compared against itself cannot fail.
    #[test]
    fn the_deciding_tier_matches_dec_150s_per_kind_ruling() {
        let ruling: [(RecordKind, &[&str]); 7] = [
            (
                RecordKind::Assumption,
                &["claim", "confidence", "basis", "invalidated_by"],
            ),
            (RecordKind::Decision, &["context", "choice", "rationale"]),
            (RecordKind::Question, &["question", "why_matters", "answer"]),
            (
                RecordKind::Constraint,
                &["statement", "source", "applies_to", "waiver_reason"],
            ),
            (RecordKind::Evidence, &["datum", "provenance", "confidence"]),
            (RecordKind::Hypothesis, &["proposition", "predicts"]),
            // Concept's row is empty by design (DEC-172/DEC-173) — a case, not an
            // exception: no rows, so no tiers.
            (RecordKind::Concept, &[]),
        ];

        for (kind, deciding) in ruling {
            let tabled: Vec<&str> = facet_fields(kind)
                .iter()
                .filter(|row| row.tier == Tier::Deciding)
                .map(|row| row.name)
                .collect();
            assert_eq!(
                tabled,
                deciding.to_vec(),
                "{}: the Deciding rows must be exactly DEC-150's ruling, in template order",
                kind.as_str()
            );
        }
    }

    /// `T2`'s canary — the typed side of the same read-through-serde bargain.
    ///
    /// `facet_field_values` gets its values by looking each table row's `name` up in
    /// the typed facet's serde form, so a struct field whose name has drifted from
    /// its row name would silently project as `Absent` and quietly empty a render.
    /// This convicts that: for every kind, the serde key set of the typed facet
    /// equals its row names, and each row's serialised value agrees with the shape
    /// the row declares.
    #[test]
    fn each_kinds_typed_facet_serialises_exactly_its_table_row() {
        let full_input = populated_union();

        for kind in RecordKind::ALL {
            let facet = validate_facet(kind, raw_facet_from(&full_input))
                .expect("the fully populated union validates for every kind");
            let (dispatched, serialised) = facet_serde_form(&facet);
            assert_eq!(
                dispatched,
                kind,
                "{}: the variant dispatch must report its own kind",
                kind.as_str()
            );

            let object = serialised
                .as_object()
                .expect("a typed facet serialises to an object");
            let on_the_wire: BTreeSet<&str> = object.keys().map(String::as_str).collect();
            let row: BTreeSet<&str> = facet_fields(kind).iter().map(|f| f.name).collect();
            assert_eq!(
                on_the_wire,
                row,
                "{}: the typed facet's serde keys must EQUAL its table row",
                kind.as_str()
            );

            for field in facet_fields(kind) {
                let value = object
                    .get(field.name)
                    .expect("the key sets just compared equal");
                match field.shape {
                    FieldShape::Text | FieldShape::Date | FieldShape::Closed(_) => assert!(
                        value.is_null() || value.is_string(),
                        "{}: {} is declared {:?} so it must serialise null-or-string, got {value}",
                        kind.as_str(),
                        field.name,
                        field.shape
                    ),
                    FieldShape::List => assert!(
                        value.is_array(),
                        "{}: {} is declared List so it must serialise to an array, got {value}",
                        kind.as_str(),
                        field.name
                    ),
                }
            }
        }
    }

    /// `R2` — every closed enum's serde token equals its `as_str`.
    ///
    /// `EX-8` claims the closed facet tokens still render via their enum's `as_str`
    /// after the hand-written per-kind matches are gone. They now render through
    /// serde instead, so this makes that claim true **by test** rather than by the
    /// doc comment on each `as_str`. The variant list is not restated — it comes
    /// from `clap::ValueEnum::value_variants`, which every one of the four derives.
    #[test]
    fn every_closed_enums_serde_token_equals_its_as_str() {
        fn check<E>(as_str: impl Fn(E) -> &'static str)
        where
            E: clap::ValueEnum + Copy + Serialize + std::fmt::Debug + 'static,
        {
            for variant in E::value_variants() {
                assert_eq!(
                    serde_json::to_value(variant).expect("a closed token serialises"),
                    serde_json::Value::String(as_str(*variant).to_owned()),
                    "{variant:?}: the serde token must equal as_str"
                );
            }
        }
        check(Confidence::as_str);
        check(Provenance::as_str);
        check(Basis::as_str);
        check(ConstraintSource::as_str);
    }

    /// `VT-3` — the `Facets` field set is an order-preserving **subsequence** of the
    /// full field set, for every kind.
    ///
    /// One input read two ways in the same test: one fully-populated facet per kind,
    /// projected at `TierFilter::All` and at `Only(Tier::Deciding)`. The old reading
    /// is pinned and the new rule is shown to be what moved the answer.
    ///
    /// A subsequence, never a prefix and never merely a subset: a decision's
    /// deciding fields are template positions 1, 2 and 4, and an assumption's are 1,
    /// 2, 3 and 7, so a prefix assertion or a `BTreeSet` subset assertion would both
    /// pass while missing the property.
    ///
    /// What this does NOT cover: a fully-populated fixture never yields
    /// `FacetValue::Absent`, so the text-conceals / JSON-emits-null asymmetry is
    /// proved by the byte-exact `show` goldens, not here. Do not widen this test to
    /// reach for it.
    #[test]
    fn facets_fields_are_a_subsequence_of_full_in_template_order() {
        let full_input = populated_union();

        for kind in RecordKind::ALL {
            let facet = validate_facet(kind, raw_facet_from(&full_input))
                .expect("the fully populated union validates for every kind");
            let projected = facet_field_values(&facet, TierFilter::All);
            let full: Vec<&str> = projected.iter().map(|f| f.key).collect();
            let facets: Vec<&str> = facet_field_values(&facet, TierFilter::Only(Tier::Deciding))
                .iter()
                .map(|f| f.key)
                .collect();

            if kind == RecordKind::Concept {
                // A case, not an exception — and stated explicitly, because two
                // empty lists satisfy every subsequence check vacuously.
                assert!(
                    full.is_empty() && facets.is_empty(),
                    "concept's facet is empty by design at both filters"
                );
                continue;
            }

            // Anti-vacuity for the other six.
            assert!(
                !full.is_empty(),
                "{}: the unfiltered projection must not be empty",
                kind.as_str()
            );
            assert!(
                !facets.is_empty(),
                "{}: every non-concept kind has at least one deciding field",
                kind.as_str()
            );

            // The tier the projection reports agrees with the filter it implements.
            let by_reported_tier: Vec<&str> = projected
                .iter()
                .filter(|f| f.tier == Tier::Deciding)
                .map(|f| f.key)
                .collect();
            assert_eq!(
                by_reported_tier,
                facets,
                "{}: filtering the unfiltered projection by its own tier column must \
                 give the same keys as asking for that tier",
                kind.as_str()
            );

            if kind == RecordKind::Decision {
                // Teeth for the walk below: DEC's deciding fields sit at template
                // positions 1, 2 and 4, so the subsequence is deliberately NOT a
                // prefix. If this ever becomes a prefix the walk has stopped
                // discriminating and the assertion should be re-derived, not deleted.
                assert_ne!(
                    full.get(..facets.len()),
                    Some(facets.as_slice()),
                    "decision's deciding fields must not be a prefix of its full set"
                );
            }

            let mut matched = 0usize;
            for key in &full {
                if facets.get(matched) == Some(key) {
                    matched += 1;
                }
            }
            assert_eq!(
                matched,
                facets.len(),
                "{}: {facets:?} must be an order-preserving subsequence of {full:?}",
                kind.as_str()
            );
        }
    }
    /// `R5` — every shipped `install/templates/knowledge-*.toml` seeds exactly its
    /// kind's row: no more, no fewer (`VT-2`, `EX-5`).
    ///
    /// A *standing* pin. Today's templates already agree (discharged by hand during
    /// RV-349), so this goes green on first run and cannot stage a red — what it
    /// guards is the invariant across future edits. Under the F-1 write posture a
    /// dropped seed key silently converts every existing record of that kind into
    /// one the writer refuses, which is a corpus-wide failure from a one-line
    /// template edit.
    ///
    /// The template path is not restated: `render_record_toml_seed`'s own `match`
    /// is the single source of the kind → path mapping, so calling it means this
    /// test cannot drift from production's choice of file.
    ///
    /// Concept is a case, not an exception: its bare `[facet]` header parses to an
    /// empty table and equals its empty row, which is what makes the F-1 posture
    /// well-defined for a kind with no fields.
    #[test]
    fn each_shipped_template_seeds_exactly_its_kinds_facet_row() {
        for kind in RecordKind::ALL {
            let seeded = render_record_toml_seed(kind, 1, "slug", "title", "2026-01-01")
                .expect("the shipped template renders");
            let parsed: toml::Table = seeded.parse().expect("a seeded record is valid TOML");

            let seeded_keys: BTreeSet<&str> = parsed
                .get("facet")
                .expect("every knowledge template carries a [facet] header")
                .as_table()
                .expect("[facet] is a table")
                .keys()
                .map(String::as_str)
                .collect();
            let row: BTreeSet<&str> = facet_fields(kind).iter().map(|f| f.name).collect();

            assert_eq!(
                seeded_keys,
                row,
                "{}: the shipped template must seed exactly its table row",
                kind.as_str()
            );
        }
    }

    /// `I3b` — no row names a field twice.
    ///
    /// `I2` and `I3` both compare sets, which collapse a duplicate silently while
    /// every consumer that *iterates* a row sees the field twice: a duplicated
    /// clap flag, a doubled write, a doubled coverage row. RV-349 `F-3` round two.
    /// Multiplicity *across* rows stays legitimate — `confidence` is owned by two
    /// kinds — and this says nothing about it.
    #[test]
    fn no_facet_row_names_a_field_twice() {
        for kind in RecordKind::ALL {
            let row = facet_fields(kind);
            let distinct: BTreeSet<&str> = row.iter().map(|f| f.name).collect();
            assert_eq!(
                row.len(),
                distinct.len(),
                "{}: each row must name every field exactly once",
                kind.as_str()
            );
        }
    }

    // -----------------------------------------------------------------------
    // `plan_facet_edits` — the pure seam (SL-249 PHASE-04 T2)
    //
    // Every decision lives here and none of it touches a filesystem. The row it
    // resolves against is `facet_fields`'s, and a `Closed` token is checked
    // against that row's OWN `KNOWN` slice — no token is retyped (STD-001).
    // -----------------------------------------------------------------------

    fn text<'a>(field: &'a str, value: &str) -> RawEdit<'a> {
        RawEdit {
            field,
            value: RawValue::Text(value.to_string()),
        }
    }

    fn list<'a>(field: &'a str, values: &[&str]) -> RawEdit<'a> {
        RawEdit {
            field,
            value: RawValue::List(values.iter().map(|s| (*s).to_string()).collect()),
        }
    }

    #[test]
    fn plan_refuses_a_field_no_kind_owns() {
        let err = plan_facet_edits(RecordKind::Question, &[text("nonesuch", "v")]).unwrap_err();
        assert!(
            matches!(err, FacetEditRefusal::UnknownField { ref field, kind }
                if field == "nonesuch" && kind == RecordKind::Question),
            "expected UnknownField, got {err:?}"
        );
        let rendered = err.to_string();
        assert!(rendered.contains("nonesuch"), "names the field: {rendered}");
        assert!(rendered.contains("question"), "names the kind: {rendered}");
    }

    /// The cross-kind case the design's equality argument turns on: `choice` is a
    /// real facet field, but a *decision's*. A question must refuse it.
    #[test]
    fn plan_refuses_another_kinds_field() {
        assert!(plan_facet_edits(RecordKind::Decision, &[text("choice", "x")]).is_ok());
        let err = plan_facet_edits(RecordKind::Question, &[text("choice", "x")]).unwrap_err();
        assert!(
            matches!(err, FacetEditRefusal::UnknownField { ref field, .. } if field == "choice"),
            "expected UnknownField, got {err:?}"
        );
    }

    /// The token is checked against the row's own `KNOWN` slice, so this test
    /// names no token of its own — it asks the table for one it does not hold.
    #[test]
    fn plan_refuses_an_unknown_closed_token() {
        let err =
            plan_facet_edits(RecordKind::Assumption, &[text("confidence", "banana")]).unwrap_err();
        let FacetEditRefusal::BadToken {
            ref field,
            ref value,
            known,
        } = err
        else {
            panic!("expected BadToken, got {err:?}");
        };
        assert_eq!(field, "confidence");
        assert_eq!(value, "banana");
        assert_eq!(known, Confidence::KNOWN);
        let rendered = err.to_string();
        for token in Confidence::KNOWN {
            assert!(rendered.contains(token), "names {token}: {rendered}");
        }
    }

    #[test]
    fn plan_refuses_a_list_value_on_a_text_field() {
        let err =
            plan_facet_edits(RecordKind::Decision, &[list("rationale", &["a", "b"])]).unwrap_err();
        assert!(
            matches!(err, FacetEditRefusal::ShapeMismatch { ref field, .. } if field == "rationale"),
            "expected ShapeMismatch, got {err:?}"
        );
    }

    #[test]
    fn plan_refuses_a_text_value_on_a_list_field() {
        let err = plan_facet_edits(RecordKind::Decision, &[text("alternatives", "a")]).unwrap_err();
        assert!(
            matches!(err, FacetEditRefusal::ShapeMismatch { ref field, .. } if field == "alternatives"),
            "expected ShapeMismatch, got {err:?}"
        );
    }

    /// D6 — `""` is always the clear, and bypasses `Closed` token validation.
    /// `optional_enum` maps `""` to `None` *before* parsing, so `""` is the read
    /// model's own cleared form; validating it against `KNOWN` would make closed
    /// fields the one uncleanable kind of field.
    #[test]
    fn plan_accepts_the_empty_clear_on_a_closed_field() {
        let planned = plan_facet_edits(RecordKind::Assumption, &[text("confidence", "")]).unwrap();
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].field.name, "confidence");
        assert_eq!(planned[0].value, RawValue::Text(String::new()));
    }

    #[test]
    fn plan_accepts_the_empty_clear_on_a_text_field() {
        let planned = plan_facet_edits(RecordKind::Decision, &[text("rationale", "")]).unwrap();
        assert_eq!(planned[0].value, RawValue::Text(String::new()));
    }

    /// An empty list is the list-shaped clear — `--applies-to` with no values.
    #[test]
    fn plan_accepts_the_empty_list_clear() {
        let planned = plan_facet_edits(RecordKind::Constraint, &[list("applies_to", &[])]).unwrap();
        assert_eq!(planned[0].value, RawValue::List(Vec::new()));
    }

    #[test]
    fn plan_preserves_the_callers_order() {
        let given = [
            text("decided_by", "david"),
            list("alternatives", &["a", "b"]),
            text("context", "why"),
        ];
        let planned = plan_facet_edits(RecordKind::Decision, &given).unwrap();
        let names: Vec<&str> = planned.iter().map(|e| e.field.name).collect();
        assert_eq!(names, vec!["decided_by", "alternatives", "context"]);
    }

    /// Concept owns no facet field, so every field is unknown to it (D10 gives
    /// the CLI its own refusal; this is the seam's).
    #[test]
    fn plan_refuses_every_field_for_a_concept() {
        let err = plan_facet_edits(RecordKind::Concept, &[text("claim", "x")]).unwrap_err();
        assert!(matches!(err, FacetEditRefusal::UnknownField { .. }));
    }

    // -----------------------------------------------------------------------
    // `apply_facet_edits` — the thin shell (SL-249 PHASE-04 T3)
    // -----------------------------------------------------------------------

    /// EX-1 — one field of each shape written through the seam and read back
    /// through `validate_facet`, which is the oracle for "written, read back".
    #[test]
    fn apply_writes_each_shape_and_reads_back_through_validate_facet() {
        let root = edit_root("apply-shapes");
        seed_record(&root, RecordKind::Decision, 7, &facet_bearing_decision());
        let path = record_toml_path(&root, RecordKind::Decision, 7);

        let edits = plan_facet_edits(
            RecordKind::Decision,
            &[
                text("rationale", "a fresh reason"),
                list("alternatives", &["x", "y", "z"]),
                text("decided_by", "someone else"),
            ],
        )
        .unwrap();
        let changed = apply_facet_edits(&path, "DEC-007", &edits).unwrap();
        assert!(changed, "a real value change writes");

        let record = read_record(&root, RecordKind::Decision, 7).unwrap();
        let RecordFacet::Decision(ref facet) = record.facet else {
            panic!("a decision reads back a decision facet");
        };
        assert_eq!(facet.rationale.as_deref(), Some("a fresh reason"));
        assert_eq!(facet.alternatives, vec!["x", "y", "z"]);
        assert_eq!(facet.decided_by.as_deref(), Some("someone else"));
        // Untouched siblings survive.
        assert_eq!(facet.context.as_deref(), Some("the context"));
        assert_eq!(facet.choice.as_deref(), Some("the choice"));
    }

    /// I6 / EX-4 / EX-7 — a managed key absent from `[facet]` is damage, not a
    /// normal path. The refusal names the record AND the key, and the assertion
    /// is on the file's BYTES, never on the error text.
    #[test]
    fn apply_refuses_an_absent_key_and_leaves_the_file_byte_identical() {
        let root = edit_root("apply-absent-key");
        let damaged = facet_bearing_decision().replace("choice       = \"the choice\"\n", "");
        assert!(!damaged.contains("choice"), "the key really is gone");
        seed_record(&root, RecordKind::Decision, 7, &damaged);
        let path = record_toml_path(&root, RecordKind::Decision, 7);
        let before = std::fs::read(&path).unwrap();

        let edits =
            plan_facet_edits(RecordKind::Decision, &[text("choice", "a new choice")]).unwrap();
        let err = apply_facet_edits(&path, "DEC-007", &edits).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("DEC-007"), "names the record: {msg}");
        assert!(msg.contains("choice"), "names the key: {msg}");

        assert_eq!(
            before,
            std::fs::read(&path).unwrap(),
            "a refusal writes nothing at all"
        );
    }

    // -----------------------------------------------------------------------
    // I11 / VT-3 — edit preservation (SL-249 PHASE-04 T4)
    //
    // Asserted by D8's THREE-REGION partition, never by a whole-file equality
    // built from a string `replace`. `toml_edit`'s `insert` preserves an existing
    // key and its decor but RESETS the value's decor, so a fixture whose values
    // are column-aligned would make a substituted-text equality a coin flip on
    // alignment. Splitting the file instead removes the gamble.
    //
    // `inert_tail` is deliberately NOT used here: it slices from `\n[facet]`
    // onward, which is precisely the region this phase writes. It is PHASE-08's
    // oracle, not this one's.
    // -----------------------------------------------------------------------

    /// D8's partition: everything above `[facet]`, the `[facet]` region itself,
    /// and everything from `[evidence]` on (which carries `[relationships]`, the
    /// hand-written comment and the `[[relation]]` row).
    fn three_regions(text: &str) -> (&str, &str, &str) {
        let facet_at = text
            .find("\n[facet]")
            .expect("the fixture carries a [facet] table");
        let evidence_at = text
            .find("\n[evidence]")
            .expect("the fixture carries an [evidence] table");
        (
            text.get(..facet_at).unwrap_or_default(),
            text.get(facet_at..evidence_at).unwrap_or_default(),
            text.get(evidence_at..).unwrap_or_default(),
        )
    }

    #[test]
    fn apply_preserves_every_byte_it_did_not_intend_to_change() {
        // The values these edits are expected to leave behind, as TOML source.
        // Read off the line's right-hand side after trimming, so the assertion
        // never gambles on `toml_edit`'s value decor.
        const EDITED: &[(&str, &str)] = &[
            ("rationale", "\"a fresh reason\""),
            ("consequences", "[\"c\", \"d\"]"),
        ];

        let root = edit_root("i11-preservation");
        seed_record(&root, RecordKind::Decision, 7, &facet_bearing_decision());
        let path = record_toml_path(&root, RecordKind::Decision, 7);
        let before = std::fs::read_to_string(&path).unwrap();

        let plan = || {
            plan_facet_edits(
                RecordKind::Decision,
                &[
                    text("rationale", "a fresh reason"),
                    list("consequences", &["c", "d"]),
                ],
            )
            .unwrap()
        };
        assert!(apply_facet_edits(&path, "DEC-007", &plan()).unwrap());
        let after = std::fs::read_to_string(&path).unwrap();

        let (head_before, facet_before, tail_before) = three_regions(&before);
        let (head_after, facet_after, tail_after) = three_regions(&after);

        // (a) everything above `[facet]`.
        assert_eq!(
            head_before, head_after,
            "the meta tier above [facet] must be byte-identical"
        );
        // (b) `[evidence]`, `[relationships]`, the comment, `[[relation]]`.
        assert_eq!(
            tail_before, tail_after,
            "everything from [evidence] on must be byte-identical"
        );
        // The test would be vacuous if nothing had moved.
        assert_ne!(
            facet_before, facet_after,
            "the [facet] region really was written"
        );

        // (c) inside `[facet]`, line by line and in place.
        let lines_before: Vec<&str> = facet_before.lines().collect();
        let lines_after: Vec<&str> = facet_after.lines().collect();
        assert_eq!(
            lines_before.len(),
            lines_after.len(),
            "no line is added to or removed from [facet]:\n{facet_after}"
        );
        for (line_before, line_after) in lines_before.iter().zip(&lines_after) {
            let key = line_before.split('=').next().unwrap_or_default().trim();
            match EDITED.iter().find(|(edited, _)| *edited == key) {
                Some((_, want)) => {
                    let got = line_after
                        .split_once('=')
                        .expect("an edited line is a key/value pair")
                        .1
                        .trim();
                    assert_eq!(got, *want, "`{key}` should hold the new value");
                }
                None => assert_eq!(
                    line_before, line_after,
                    "`{key}` was not edited and must be byte-identical"
                ),
            }
        }
        // Named explicitly, because it is the whole point of the fixture change:
        // a key no `facet_fields` row and no `RawFacet` field knows about.
        assert!(
            after.contains("notes        = \"keep me\""),
            "the unknown [facet] sibling survives verbatim:\n{after}"
        );

        // Idempotence: the same edits again write nothing at all.
        assert!(
            !apply_facet_edits(&path, "DEC-007", &plan()).unwrap(),
            "a second identical application is a no-op"
        );
        assert_eq!(
            after,
            std::fs::read_to_string(&path).unwrap(),
            "a no-op leaves the file byte-identical"
        );
    }

    // -----------------------------------------------------------------------
    // VT-4 / EX-8 — the subverb surface, with `facet_fields` as its ORACLE
    // (SL-249 PHASE-04 T6)
    //
    // The args are hand-declared, as the rest of this CLI is (D3); the table is
    // their oracle, not their source. `find_subcommand` IS the subverb-name pin
    // — it fails for free when a subverb is missing or misnamed.
    // -----------------------------------------------------------------------

    /// A facet field's flag spelling — `_` → `-`. One derivation, shared by the
    /// oracle here and the round-trip generator below (STD-001).
    fn kebab(name: &str) -> String {
        name.replace('_', "-")
    }

    /// One knowledge verb's built subcommand, with clap's generated args in
    /// place.
    ///
    /// Only the `knowledge` subtree is built, never the whole `Cli`:
    /// `Command::build` recurses every sibling, and `config set`'s
    /// `required` + `required_unless_present` positional trips clap's debug
    /// assert on the way past (ISS-330). Drop the narrowing once that is fixed.
    fn built_knowledge_verb(verb: &str) -> clap::Command {
        use clap::CommandFactory;
        let mut knowledge = <crate::Cli as CommandFactory>::command()
            .find_subcommand("knowledge")
            .expect("`knowledge` is a top-level command")
            .clone();
        knowledge.build();
        knowledge
            .find_subcommand(verb)
            .unwrap_or_else(|| panic!("`{verb}` is a knowledge verb"))
            .clone()
    }

    #[test]
    fn every_subverbs_flags_are_exactly_its_kinds_facet_row() {
        let edit = built_knowledge_verb("edit");
        for kind in RecordKind::ALL {
            let sub = edit
                .find_subcommand(kind.as_str())
                .unwrap_or_else(|| panic!("`knowledge edit {}` is a subverb", kind.as_str()));
            let longs: BTreeSet<&str> = sub
                .get_arguments()
                .filter_map(clap::Arg::get_long)
                .collect();
            // Excluded below — asserted present FIRST, so a rename can never
            // turn the filter vacuous and pass an empty comparison.
            for common in ["help", "path"] {
                assert!(
                    longs.contains(common),
                    "`knowledge edit {}` declares --{common}: {longs:?}",
                    kind.as_str()
                );
            }
            let declared: BTreeSet<String> = longs
                .iter()
                .filter(|long| !matches!(**long, "help" | "path"))
                .map(|long| (*long).to_string())
                .collect();
            let expected: BTreeSet<String> = facet_fields(kind)
                .iter()
                .map(|row| kebab(row.name))
                .collect();
            assert_eq!(
                declared,
                expected,
                "`knowledge edit {}`'s flags must equal its facet row",
                kind.as_str()
            );
        }
    }

    /// Every facet flag's help comes from its row, and a closed field's help
    /// lists every legal value (IMP-135).
    #[test]
    fn every_facet_flags_help_is_derived_from_its_row() {
        let edit = built_knowledge_verb("edit");
        for kind in RecordKind::ALL {
            let sub = edit.find_subcommand(kind.as_str()).unwrap();
            for row in facet_fields(kind) {
                let arg = sub
                    .get_arguments()
                    .find(|arg| arg.get_id().as_str() == row.name)
                    .unwrap();
                let help = arg.get_help().map(ToString::to_string).unwrap_or_default();
                assert!(help.starts_with(row.meaning), "{}: {help}", row.name);
                if let FieldShape::Closed(known) = row.shape {
                    for token in known {
                        assert!(help.contains(token), "{} omits {token}: {help}", row.name);
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // VT-1 / EX-1 — the generated round-trip, driven from ARGV (SL-249 T7)
    //
    // GENERATED over `facet_fields`: no field list is written here, so a new
    // row joins the coverage without a test edit. Driven through
    // `Cli::try_parse_from` rather than a hand-built args struct (D5) — that is
    // what lets it see the one thing VT-4 structurally cannot: a flag that is
    // DECLARED but never MAPPED to a `RawEdit`, which satisfies the name oracle
    // and silently writes nothing. R2 names this the phase's likeliest defect.
    // -----------------------------------------------------------------------

    /// A shipped-template record on disk — the real scaffold, not a hand-built
    /// fixture, so the F-1 `RequirePresent` posture meets the seeded keys it was
    /// designed against (A2).
    fn seed_from_template(root: &Path, kind: RecordKind, id: u32) {
        let seeded = render_record_toml_seed(kind, id, "slug", "title", "2026-01-01")
            .expect("the shipped template renders");
        seed_record(root, kind, id, &seeded);
    }

    /// The argv value for a row, and the `[facet]` line the read model must
    /// render back for it. Both derive from the row's own shape — a `Closed`
    /// row's token is its own `KNOWN`'s first, never a retyped literal
    /// (STD-001).
    fn round_trip_case(row: &FacetFieldRow) -> (String, String) {
        match row.shape {
            FieldShape::List => (
                "a,b".to_string(),
                list_line(row.name, &["a".to_string(), "b".to_string()]),
            ),
            FieldShape::Closed(known) => {
                let token = *known.first().expect("a closed row knows a token");
                (token.to_string(), opt_text_line(row.name, Some(token)))
            }
            FieldShape::Date => (
                FIXTURE_DATE.to_string(),
                opt_text_line(row.name, Some(FIXTURE_DATE)),
            ),
            FieldShape::Text => {
                let value = format!("v-{}", row.name);
                let line = opt_text_line(row.name, Some(&value));
                (value, line)
            }
        }
    }

    /// Parse an argv line to its facet subverb and run it, exactly as `dispatch`
    /// does — the seam under test is `raw_edits()`, so the test must reach it
    /// the way production does.
    fn drive_subverb(argv: &[&str]) -> anyhow::Result<String> {
        use clap::Parser;
        let cli = crate::Cli::try_parse_from(argv)
            .unwrap_or_else(|err| panic!("{argv:?} should parse: {err}"));
        let crate::commands::cli::Command::Knowledge { command } = cli.command else {
            panic!("{argv:?} is a knowledge command");
        };
        let KnowledgeCommand::Edit {
            facet: Some(sub), ..
        } = command
        else {
            panic!("{argv:?} dispatches to a facet subverb, not the kind-blind verb");
        };
        let (kind, target, raws) = sub.raw_edits();
        let mut out = Vec::new();
        run_facet_edit(target.path.clone(), kind, &target.id, &raws, &mut out)?;
        Ok(String::from_utf8(out).expect("the post-state print is utf8"))
    }

    #[test]
    fn every_facet_field_round_trips_from_argv_through_its_subverb() {
        for kind in RecordKind::ALL {
            for row in facet_fields(kind) {
                let root = edit_root(&format!("vt1-{}-{}", kind.as_str(), row.name));
                seed_from_template(&root, kind, 3);
                let canonical = kind.canonical_id(3);
                let (value, expected_line) = round_trip_case(row);
                let flag = format!("--{}", kebab(row.name));
                let root_arg = root.to_str().expect("a utf8 scratch root");

                let printed = drive_subverb(&[
                    "doctrine",
                    "knowledge",
                    "edit",
                    kind.as_str(),
                    &canonical,
                    "-p",
                    root_arg,
                    &flag,
                    &value,
                ])
                .unwrap_or_else(|err| panic!("`{} {flag}` should write: {err}", kind.as_str()));

                // `read_record` runs `validate_facet` — the oracle for "written,
                // read back" (EX-1). `render_facet` then re-emits the TYPED
                // facet, so the assertion is on the read model's own view of the
                // value and not on the bytes we just wrote.
                let record = read_record(&root, kind, 3).unwrap_or_else(|err| {
                    panic!("`{} {flag}` should read back: {err}", kind.as_str())
                });
                let rendered = render_facet(&record.facet);
                assert!(
                    rendered.contains(&expected_line),
                    "`knowledge edit {} {flag}` should leave `{}`:\n{rendered}",
                    kind.as_str(),
                    expected_line.trim_end()
                );
                assert!(
                    printed.contains(&canonical) && printed.contains(row.name),
                    "the post-state print names the record and the field: {printed}"
                );
                let _ = std::fs::remove_dir_all(&root);
            }
        }
    }

    // -----------------------------------------------------------------------
    // VT-5 / EX-2 / EX-3 / EX-7 — the refusal catalogue (SL-249 PHASE-04 T8)
    //
    // Every case asserts the record's BYTES, both tiers, rather than only
    // reading the error text back: EX-7 is "the record is left untouched", and
    // only the bytes can say that. The message assertions pin the remedy the
    // refusal owes its caller; the bytes are the criterion.
    // -----------------------------------------------------------------------

    /// Both authored tiers of one record, verbatim. Read as text rather than
    /// as `Vec<u8>`: `String` equality *is* byte equality, and it is the form a
    /// failure can be read in.
    fn record_tiers(root: &Path, kind: RecordKind, id: u32) -> (String, String) {
        (
            std::fs::read_to_string(record_toml_path(root, kind, id)).expect("the toml tier"),
            std::fs::read_to_string(record_dir(root, kind, id).join(format!("record-{id:03}.md")))
                .expect("the prose tier"),
        )
    }

    /// Seed one record from the shipped template, drive `knowledge edit <tail>`
    /// against it, and assert it was refused with BOTH tiers byte-identical.
    /// Returns the refusal message so a case can additionally pin its remedy.
    fn refused_leaving_bytes_intact(
        scratch: &str,
        kind: RecordKind,
        id: u32,
        tail: &[&str],
    ) -> String {
        let root = edit_root(scratch);
        seed_from_template(&root, kind, id);
        let before = record_tiers(&root, kind, id);

        let mut argv = vec!["doctrine", "knowledge", "edit"];
        argv.extend_from_slice(tail);
        argv.push("-p");
        argv.push(root.to_str().expect("a utf8 scratch root"));
        let err = drive_subverb(&argv).expect_err("this invocation must be refused");

        assert_eq!(
            before,
            record_tiers(&root, kind, id),
            "{tail:?}: a refusal writes nothing to either tier"
        );
        let _ = std::fs::remove_dir_all(&root);
        err.to_string()
    }

    /// (a) EX-3 — the subverb names one kind, the id carries another. The
    /// refusal names the subverb that would have worked.
    #[test]
    fn vt5_kind_mismatch_is_refused_naming_the_right_subverb() {
        let msg = refused_leaving_bytes_intact(
            "vt5-a",
            RecordKind::Decision,
            7,
            &["assumption", "DEC-007", "--claim", "x"],
        );
        assert!(msg.contains("DEC-007"), "names the record: {msg}");
        assert!(
            msg.contains("knowledge edit decision"),
            "names the subverb that would have worked: {msg}"
        );
    }

    /// (b) EX-2 / D10 — a concept carries no facet fields, so the subverb
    /// exists only to refuse, naming the kind-blind verb with the caller's id.
    #[test]
    fn vt5_concept_is_refused_naming_the_kind_blind_verb() {
        let msg =
            refused_leaving_bytes_intact("vt5-b", RecordKind::Concept, 3, &["concept", "CPT-003"]);
        assert!(msg.contains("carry no facet fields"), "says why: {msg}");
        assert!(
            msg.contains("knowledge edit CPT-003"),
            "names the kind-blind verb with the caller's own id: {msg}"
        );
    }

    /// (c) No field flag is not an edit — the kind-dispatched mirror of
    /// `run_edit`'s at-least-one-flag guard.
    #[test]
    fn vt5_no_field_flag_is_refused() {
        let msg = refused_leaving_bytes_intact(
            "vt5-c",
            RecordKind::Decision,
            7,
            &["decision", "DEC-007"],
        );
        assert!(
            msg.contains("requires at least one field flag"),
            "mirrors `run_edit`'s guard: {msg}"
        );
    }

    /// (d) An unknown `Closed` token is refused by `plan_facet_edits`, before
    /// the document is opened at all. The known set comes from the row's own
    /// `KNOWN` slice, so this test retypes no token (STD-001).
    #[test]
    fn vt5_unknown_closed_token_is_refused_before_the_document_opens() {
        let msg = refused_leaving_bytes_intact(
            "vt5-d",
            RecordKind::Assumption,
            3,
            &["assumption", "ASM-003", "--confidence", "banana"],
        );
        assert!(msg.contains("ASM-003"), "names the record: {msg}");
        assert!(msg.contains("banana"), "names the rejected token: {msg}");
        for token in Confidence::KNOWN {
            assert!(msg.contains(token), "lists the known token {token}: {msg}");
        }
    }

    // -----------------------------------------------------------------------
    // EN-2 — the extracted status-vocabulary guard (SL-249 PHASE-05 T1)
    //
    // T1 is a pure refactor and so cannot stage a BEHAVIOURAL red. Two
    // compensating controls stand in its place, and both are named here:
    //
    // - C1 is the test below. It was written BEFORE `ensure_status_token`
    //   existed, so its first run was a compile failure (E0425) — the same red
    //   PHASE-04's T1 used. A test written after the item it names compiles and
    //   passes on sight and proves nothing.
    // - C2 is `tests/e2e_knowledge_cli_golden.rs::
    //   knowledge_status_refuses_a_foreign_kind_state`, which already existed
    //   and pins the refusal SENTENCE byte-for-byte through argv. It is left
    //   UNEDITED: it was green before the extraction and must be green after,
    //   which is the whole claim a pure refactor makes.
    // -----------------------------------------------------------------------

    /// C1 — the guard refuses a token from another kind's vocabulary, and the
    /// refusal names the kind and lists its own vocabulary. The known set is
    /// read from `statuses`, never retyped (STD-001).
    #[test]
    fn ensure_status_token_refuses_a_foreign_kind_state() {
        ensure_status_token(RecordKind::Assumption, "held")
            .expect("`held` is an assumption status");

        let err = ensure_status_token(RecordKind::Assumption, "accepted")
            .expect_err("`accepted` is a decision status, not an assumption's");
        assert_eq!(
            err.to_string(),
            format!(
                "`accepted` is not a assumption status (known: {})",
                statuses(RecordKind::Assumption).join(", ")
            )
        );
    }

    /// The guard is total over the vocabulary it is given: every token of every
    /// kind passes for its own kind. Generated, so a new status token joins the
    /// coverage without a test edit.
    #[test]
    fn ensure_status_token_admits_every_token_of_its_own_kind() {
        for kind in RecordKind::ALL {
            for state in statuses(kind) {
                ensure_status_token(kind, state).unwrap_or_else(|err| {
                    panic!("{}/{state} is its own token: {err}", kind.as_str())
                });
            }
        }
    }

    // -----------------------------------------------------------------------
    // EX-2 / EX-3 / VT-2 — the settleable derivation and its pins
    // (SL-249 PHASE-05 T2)
    //
    // The annotation may add DETAIL to the derived set; it may not EXTEND it.
    // P-b is what says so, and it is an equality in both directions.
    // -----------------------------------------------------------------------

    /// P-a — every captured field name is a real field of its own kind's row.
    /// An annotation naming `reason` on a constraint (`DEC-178`'s illustrative
    /// spelling, refined to `waiver_reason` by §5.2) fails here.
    #[test]
    fn every_settlement_captures_a_field_its_kind_owns() {
        for kind in RecordKind::ALL {
            let owned: BTreeSet<&str> = facet_fields(kind).iter().map(|row| row.name).collect();
            for settlement in settlements(kind) {
                if let Some(field) = settlement.captures {
                    assert!(
                        owned.contains(field),
                        "{}/{}: `{field}` is not a field of that kind's row",
                        kind.as_str(),
                        settlement.state
                    );
                }
            }
        }
    }

    /// P-b — the annotation's state set EQUALS the derived set, per kind. An
    /// equality, both directions: a fifth authored row that the derivation does
    /// not yield fails, and a derived state the annotation forgot fails too.
    #[test]
    fn the_annotations_states_equal_the_derived_settleable_set() {
        for kind in RecordKind::ALL {
            let annotated: BTreeSet<&str> = settlements(kind).iter().map(|s| s.state).collect();
            let derived: BTreeSet<&str> = derived_settleable(kind).into_iter().collect();
            assert_eq!(
                annotated,
                derived,
                "{}: the annotation may add detail to the derived set, never extend it",
                kind.as_str()
            );
        }
    }

    /// P-c — the positive control. The union over all seven kinds is exactly
    /// `DEC-178`'s ruling table, and the two decision exclusions are asserted by
    /// name because each is excluded by a DIFFERENT leg of the intersection:
    ///
    /// - `accepted` by the FACET leg — DEC carries no `accepted_by`/`accepted_on`
    ///   (I5, EX-3, DEC-088);
    /// - `decided` by the STATUS leg — DEC *does* carry `decided_by`/`decided_on`,
    ///   but `decided` is not in `DECISION_STATUSES`.
    ///
    /// The second assertion is what makes this a control rather than a
    /// restatement: it fails against a derivation that scans facet field names
    /// and passes against one seeded from the status vocabulary (D-A).
    #[test]
    fn the_derived_settleable_union_is_exactly_the_ruling_table() {
        let union: BTreeSet<(&str, &str)> = RecordKind::ALL
            .into_iter()
            .flat_map(|kind| {
                derived_settleable(kind)
                    .into_iter()
                    .map(move |state| (kind.as_str(), state))
            })
            .collect();
        assert_eq!(
            union,
            BTreeSet::from([
                ("assumption", "invalidated"),
                ("assumption", "validated"),
                ("constraint", "waived"),
                ("question", "answered"),
            ]),
            "DEC-178's correspondence table, derived rather than listed"
        );

        let decisions = derived_settleable(RecordKind::Decision);
        assert!(
            !decisions.contains(&ACCEPTED_STATUS),
            "I5/EX-3: `accepted` is excluded by the FACET leg — a decision carries \
             no `accepted_by`/`accepted_on` — never by a named guard (DEC-088)"
        );
        assert!(
            !decisions.contains(&"decided"),
            "D-A: `decided` is excluded by the STATUS leg — a decision DOES carry \
             `decided_by`/`decided_on`, but `decided` is not in DECISION_STATUSES. \
             A facet-name-scanning derivation would yield it"
        );
    }

    /// P-d — the three kinds with no actor/date pair derive nothing. `EVD` and
    /// `HYP` carry a facet but no by/on pair (`DEC-174`); `CPT` carries no facet
    /// at all (`DEC-172`), and the empty row is a case rather than an exception.
    #[test]
    fn kinds_without_an_actor_date_pair_derive_nothing() {
        for kind in [
            RecordKind::Evidence,
            RecordKind::Hypothesis,
            RecordKind::Concept,
        ] {
            assert!(
                derived_settleable(kind).is_empty(),
                "{}: no `<state>_by`/`<state>_on` pair, so nothing is settleable",
                kind.as_str()
            );
        }
    }

    // -----------------------------------------------------------------------
    // VT-1 / EX-1 / EX-7 — `apply_settlement` writes ONCE (SL-249 PHASE-05 T3)
    //
    // The positive case is necessary and not sufficient. VT-1b and VT-1c are
    // what actually prove "one write": each damages one leg's precondition and
    // asserts the OTHER leg left no trace. A two-wrapper implementation passes
    // VT-1a and fails both.
    // -----------------------------------------------------------------------

    /// The unknown sibling every facet fixture carries — a key no
    /// `facet_fields` row names and `RawFacet` does not deserialize, so it is
    /// exactly the forward-compatibility case `I11` protects.
    const UNKNOWN_FACET_SIBLING: &str = "notes";

    /// The TOML literal a fixture gives a row, derived from the row's own shape
    /// — a `Closed` row takes its own `KNOWN`'s first token, never a retyped
    /// literal (STD-001).
    fn fixture_literal(row: &FacetFieldRow) -> String {
        match row.shape {
            FieldShape::List => "[\"a\", \"b\"]".to_string(),
            FieldShape::Closed(known) => {
                format!("\"{}\"", known.first().expect("a closed row knows a token"))
            }
            FieldShape::Date => format!("\"{FIXTURE_DATE}\""),
            FieldShape::Text => format!("\"v-{}\"", row.name),
        }
    }

    /// A facet-BEARING fixture for ANY kind, generated from that kind's own row
    /// — ONE parameterised builder rather than a near-copy per kind
    /// (`R-fixtures`; the hand-written `facet_bearing_decision` above predates
    /// it and stays as PHASE-08's own fixture).
    ///
    /// It carries every tier a byte assertion needs to mean something: a
    /// hand-written comment on the `[facet]` header, an unknown sibling inside
    /// it, populated `[evidence]` and `[relationships]` tables, a free comment,
    /// and a trailing `[[relation]]` row.
    fn facet_bearing_record(kind: RecordKind, id: u32, status: &str) -> String {
        let width = facet_fields(kind)
            .iter()
            .map(|row| row.name.len())
            .chain(std::iter::once(UNKNOWN_FACET_SIBLING.len()))
            .max()
            .unwrap_or(0);
        let mut facet = String::new();
        for row in facet_fields(kind) {
            facet.push_str(&format!(
                "{:<width$} = {}\n",
                row.name,
                fixture_literal(row)
            ));
        }
        facet.push_str(&format!("{UNKNOWN_FACET_SIBLING:<width$} = \"keep me\"\n"));

        format!(
            "\
schema = \"{SCHEMA_KNOWLEDGE}\"
version = 1

id = {id}
slug = \"test\"
title = \"Original title\"
record_kind = \"{}\"
status = \"{status}\"
created = \"2026-01-01\"
updated = \"2026-01-01\"
tags = [\"seed\"]

[facet]                         # a hand-written comment on the facet header
{facet}
[evidence]
supports    = [\"SL-249\"]
contradicts = []
notes       = [\"a note\"]

[relationships]
supersedes    = []
superseded_by = []

# a hand-written comment no verb may eat
[[relation]]
label = \"shapes\"
target = \"SL-249\"
",
            kind.as_str()
        )
    }

    /// Seed one generated fixture and hand back its root and TOML path.
    fn settle_fixture(
        scratch: &str,
        kind: RecordKind,
        id: u32,
        status: &str,
    ) -> (PathBuf, PathBuf) {
        let root = edit_root(scratch);
        seed_record(&root, kind, id, &facet_bearing_record(kind, id, status));
        let path = record_toml_path(&root, kind, id);
        (root, path)
    }

    /// The three raws a QUE settlement plans — the capture, the actor, the date.
    fn answered_edits(who: &str, answer: &str, today: &str) -> Vec<FacetEdit> {
        plan_facet_edits(
            RecordKind::Question,
            &[
                text("answer", answer),
                text("answered_by", who),
                text("answered_on", today),
            ],
        )
        .expect("the question row owns all three")
    }

    /// VT-1a — the positive case: the capture, the actor, the date, the status
    /// and the `updated` stamp all move, and the untouched tiers survive.
    #[test]
    fn vt1a_a_settlement_moves_the_capture_the_actor_the_date_and_the_status() {
        let (root, path) = settle_fixture("vt1a", RecordKind::Question, 5, "open");
        let today = crate::clock::today();
        let edits = answered_edits("david", "because the table says so", &today);

        let changed = apply_settlement(
            &path,
            "QUE-005",
            &edits,
            &[("status", "answered"), ("updated", &today)],
            &malformed_status_hint("QUE-005"),
        )
        .expect("a well-formed record settles");
        assert!(changed, "a settlement of an open question changes the file");

        let record = read_record(&root, RecordKind::Question, 5).expect("it reads back");
        let rendered = render_facet(&record.facet);
        for expected in [
            opt_text_line("answer", Some("because the table says so")),
            opt_text_line("answered_by", Some("david")),
            opt_text_line("answered_on", Some(&today)),
        ] {
            assert!(
                rendered.contains(&expected),
                "expected `{}`:\n{rendered}",
                expected.trim_end()
            );
        }
        assert_eq!(record.status, "answered", "the status moved");
        assert_eq!(record.updated, today, "the same day the capture carries");

        // The tiers the write must not eat.
        let bytes = std::fs::read_to_string(&path).expect("the toml tier");
        for survivor in [
            "# a hand-written comment on the facet header",
            "# a hand-written comment no verb may eat",
            "keep me",
            "[[relation]]",
        ] {
            assert!(bytes.contains(survivor), "`{survivor}` survived:\n{bytes}");
        }
    }

    /// VT-1b — THE ORACLE. The top-level `status` key is deleted, so the status
    /// leg takes `apply_status`'s F-1 bail. The facet leg would have succeeded,
    /// and a two-write implementation would already have landed it. Assert the
    /// file is byte-identical, facet included: that is "no intermediate state a
    /// reader could observe", made observable.
    #[test]
    fn vt1b_a_failing_status_leg_leaves_the_facet_leg_unwritten() {
        let (root, path) = settle_fixture("vt1b", RecordKind::Question, 5, "open");
        let damaged = std::fs::read_to_string(&path)
            .expect("the seeded toml")
            .replace("status = \"open\"\n", "");
        std::fs::write(&path, &damaged).expect("the damaged seed writes");

        let today = crate::clock::today();
        let edits = answered_edits("david", "an answer that must not land", &today);
        let err = apply_settlement(
            &path,
            "QUE-005",
            &edits,
            &[("status", "answered"), ("updated", &today)],
            &malformed_status_hint("QUE-005"),
        )
        .expect_err("a record with no `status` key is malformed");
        assert!(
            err.to_string().contains("malformed record QUE-005"),
            "the F-1 hint names the record: {err}"
        );

        assert_eq!(
            std::fs::read_to_string(&path).expect("the toml tier"),
            damaged,
            "the facet leg must not have landed ahead of the status leg's refusal"
        );
        let _ = root;
    }

    /// VT-1c — the mirror. The captured facet key is deleted, so the facet leg
    /// takes `RequirePresent`'s F-1 refusal. Assert `status` and `updated` did
    /// not move and the file is byte-identical.
    #[test]
    fn vt1c_a_failing_facet_leg_leaves_the_status_unmoved() {
        let (root, path) = settle_fixture("vt1c", RecordKind::Question, 5, "open");
        let damaged = std::fs::read_to_string(&path)
            .expect("the seeded toml")
            .replace("answer      = \"v-answer\"\n", "");
        assert!(
            !damaged.contains("\nanswer  "),
            "the fixture's `answer` key was removed:\n{damaged}"
        );
        std::fs::write(&path, &damaged).expect("the damaged seed writes");

        let today = crate::clock::today();
        let edits = answered_edits("david", "an answer with nowhere to go", &today);
        let err = apply_settlement(
            &path,
            "QUE-005",
            &edits,
            &[("status", "answered"), ("updated", &today)],
            &malformed_status_hint("QUE-005"),
        )
        .expect_err("a record missing a managed facet key is malformed");
        assert!(
            err.to_string().contains("`answer`"),
            "the F-1 refusal names the missing key: {err}"
        );

        assert_eq!(
            std::fs::read_to_string(&path).expect("the toml tier"),
            damaged,
            "the status leg must not have landed after the facet leg's refusal"
        );
        let record = read_record(&root, RecordKind::Question, 5).expect("it still reads");
        assert_eq!(record.status, "open", "the status did not move");
        assert_eq!(record.updated, "2026-01-01", "nor did the stamp");
    }

    // -----------------------------------------------------------------------
    // `knowledge settle` from ARGV (SL-249 PHASE-05 T4)
    //
    // Driven through `Cli::try_parse_from` and `SettleArgs::captures()` — the
    // same seam `dispatch` reaches — so a capture flag DECLARED but never
    // MAPPED is visible here, which is the drift `raw_edits` warns about one
    // tier down.
    // -----------------------------------------------------------------------

    /// Parse an argv line to the settle variant and run it exactly as
    /// `dispatch` does. Colour off: the assertions are on the text.
    fn drive_settle(argv: &[&str]) -> anyhow::Result<String> {
        use clap::Parser;
        let cli = crate::Cli::try_parse_from(argv)
            .unwrap_or_else(|err| panic!("{argv:?} should parse: {err}"));
        let crate::commands::cli::Command::Knowledge { command } = cli.command else {
            panic!("{argv:?} is a knowledge command");
        };
        let KnowledgeCommand::Settle(args) = command else {
            panic!("{argv:?} dispatches to `settle`");
        };
        let mut out = Vec::new();
        run_settle(&args, false, &mut out)?;
        Ok(String::from_utf8(out).expect("the post-state print is utf8"))
    }

    /// EX-1 end to end: one argv line moves the capture, the actor, the date
    /// and the status — and the date is `clock::today()`, never a literal
    /// (`clock::today` has no test override, carried constraint 6).
    #[test]
    fn a_question_settles_from_argv_in_one_line() {
        let (root, _) = settle_fixture("t4-que", RecordKind::Question, 5, "open");
        let root_arg = root.to_str().expect("a utf8 scratch root");

        let printed = drive_settle(&[
            "doctrine",
            "knowledge",
            "settle",
            "QUE-005",
            "answered",
            "--by",
            "david",
            "--answer",
            "the table says so",
            "-p",
            root_arg,
        ])
        .expect("a well-formed settle");

        let record = read_record(&root, RecordKind::Question, 5).expect("it reads back");
        let today = crate::clock::today();
        assert_eq!(record.status, "answered");
        assert_eq!(record.updated, today);
        let rendered = render_facet(&record.facet);
        for expected in [
            opt_text_line("answer", Some("the table says so")),
            opt_text_line("answered_by", Some("david")),
            opt_text_line("answered_on", Some(&today)),
        ] {
            assert!(
                rendered.contains(&expected),
                "expected `{}`:\n{rendered}",
                expected.trim_end()
            );
        }
        assert!(printed.contains("QUE-005"), "names the record: {printed}");
        assert!(printed.contains("answered"), "names the state: {printed}");
        for field in ["answer", "answered_by", "answered_on"] {
            assert!(printed.contains(field), "names {field}: {printed}");
        }
    }

    /// `--on` dates the disposition; `updated` still says when the record was
    /// written (DEC-426).
    #[test]
    fn settle_stores_the_given_date_and_stamps_updated_today() {
        let (root, _) = settle_fixture("on-que", RecordKind::Question, 5, "open");
        drive_settle(&[
            "doctrine",
            "knowledge",
            "settle",
            "QUE-005",
            "answered",
            "--by",
            "david",
            "--answer",
            "decided last month",
            "--on",
            "2026-01-05",
            "-p",
            root.to_str().expect("a utf8 scratch root"),
        ])
        .expect("a backdated settle");
        let record = read_record(&root, RecordKind::Question, 5).expect("it reads back");
        let rendered = render_facet(&record.facet);
        assert!(
            rendered.contains(&opt_text_line("answered_on", Some("2026-01-05"))),
            "the given date landed:\n{rendered}"
        );
        assert_eq!(record.updated, crate::clock::today());
    }

    #[test]
    fn settle_refuses_a_date_that_is_not_one_before_opening_the_record() {
        for bad in ["", "yesterday", "2026-1-5", "2026-02-30"] {
            let tail = ["ASM-003", "validated", "--by", "david", "--on", bad];
            let msg = settle_refused_before_any_open("on-bad", &tail);
            assert!(msg.contains("--on") && msg.contains("YYYY-MM-DD"), "{msg}");
        }
    }

    /// Every `_on` field is a date on every route that plans a facet edit; the
    /// empty value stays the clear.
    #[test]
    fn a_date_field_refuses_anything_but_a_date_or_the_clear() {
        for kind in RecordKind::ALL {
            for row in facet_fields(kind)
                .iter()
                .filter(|r| r.name.ends_with("_on"))
            {
                let plan = |value: &str| {
                    plan_facet_edits(
                        kind,
                        &[RawEdit {
                            field: row.name,
                            value: RawValue::Text(value.to_string()),
                        }],
                    )
                };
                assert!(plan("2026-01-05").is_ok(), "{}", row.name);
                assert!(plan("").is_ok(), "{} clears", row.name);
                let refusal = plan("garbage").expect_err(row.name).to_string();
                assert!(refusal.contains("YYYY-MM-DD"), "{refusal}");
            }
        }
    }

    /// A constraint waives with `--waiver-reason`, and an assumption validates
    /// with no capture flag at all — the two shapes the QUE case cannot show.
    #[test]
    fn the_other_settleable_kinds_settle_from_argv() {
        let (con_root, _) = settle_fixture("t4-con", RecordKind::Constraint, 12, "active");
        drive_settle(&[
            "doctrine",
            "knowledge",
            "settle",
            "CON-012",
            "waived",
            "--by",
            "david",
            "--waiver-reason",
            "superseded by the derivation",
            "-p",
            con_root.to_str().expect("a utf8 scratch root"),
        ])
        .expect("a well-formed waiver");
        let con = read_record(&con_root, RecordKind::Constraint, 12).expect("it reads back");
        assert_eq!(con.status, "waived");
        let rendered = render_facet(&con.facet);
        assert!(
            rendered.contains(&opt_text_line(
                "waiver_reason",
                Some("superseded by the derivation")
            )),
            "the waiver reason landed:\n{rendered}"
        );

        let (asm_root, _) = settle_fixture("t4-asm", RecordKind::Assumption, 3, "held");
        drive_settle(&[
            "doctrine",
            "knowledge",
            "settle",
            "ASM-003",
            "validated",
            "--by",
            "david",
            "-p",
            asm_root.to_str().expect("a utf8 scratch root"),
        ])
        .expect("an assumption captures no text, so `--by` alone suffices");
        let asm = read_record(&asm_root, RecordKind::Assumption, 3).expect("it reads back");
        assert_eq!(asm.status, "validated");
        let rendered = render_facet(&asm.facet);
        assert!(
            rendered.contains(&opt_text_line("validated_by", Some("david"))),
            "the actor landed:\n{rendered}"
        );
    }

    // -----------------------------------------------------------------------
    // VT-3 / EX-4 / EX-5 / EX-6 / I7 — the refusal catalogue
    // (SL-249 PHASE-05 T5)
    //
    // The plan's VT-3 names five cases; there are SIX. EX-4's blank capture is
    // distinct from its omitted sibling and is the one a naive implementation
    // lets through: `plan_facet_edits` reads `Text("")` as a legitimate CLEAR
    // (D6), so a blank settlement writes green unless `run_settle` stops it.
    //
    // Two observables per case, and they answer different questions:
    //
    // - the record's BYTES, both tiers, say the refusal wrote nothing;
    // - the same invocation against an id naming NO record on disk says the
    //   refusal ran BEFORE the open (EX-5). Bytes cannot distinguish "refused
    //   early" from "refused late without writing"; this can.
    // -----------------------------------------------------------------------

    /// Seed one generated fixture, drive `knowledge settle <tail>` against it,
    /// and assert it was refused with BOTH tiers byte-identical. Returns the
    /// refusal message so a case can additionally pin its remedy.
    fn settle_refused_leaving_bytes_intact(
        scratch: &str,
        kind: RecordKind,
        id: u32,
        status: &str,
        tail: &[&str],
    ) -> String {
        let (root, _) = settle_fixture(scratch, kind, id, status);
        let before = record_tiers(&root, kind, id);

        let mut argv = vec!["doctrine", "knowledge", "settle"];
        argv.extend_from_slice(tail);
        argv.push("-p");
        argv.push(root.to_str().expect("a utf8 scratch root"));
        let err = drive_settle(&argv).expect_err("this invocation must be refused");

        assert_eq!(
            before,
            record_tiers(&root, kind, id),
            "{tail:?}: a refusal writes nothing to either tier"
        );
        err.to_string()
    }

    /// EX-5's observable. The same invocation against an EMPTY root, so the id
    /// names no record on disk. A check that ran after the open would report
    /// not-found; one that ran before it repeats its own refusal.
    fn settle_refused_before_any_open(scratch: &str, tail: &[&str]) -> String {
        let root = edit_root(scratch);
        let mut argv = vec!["doctrine", "knowledge", "settle"];
        argv.extend_from_slice(tail);
        argv.push("-p");
        argv.push(root.to_str().expect("a utf8 scratch root"));
        let err = drive_settle(&argv).expect_err("this invocation must be refused");
        let msg = err.to_string();
        assert!(
            !msg.contains("not found") && !msg.contains("no record"),
            "{tail:?}: refused before the document was opened, so this is not a \
             not-found error: {msg}"
        );
        msg
    }

    /// (1) EX-4 — the capture flag omitted. The whole point of the verb: the
    /// disposition is part of resolving, not a field one may forget.
    #[test]
    fn vt3_1_an_omitted_capture_flag_is_refused() {
        let tail = &["QUE-005", "answered", "--by", "david"];
        for msg in [
            settle_refused_leaving_bytes_intact("vt3-1", RecordKind::Question, 5, "open", tail),
            settle_refused_before_any_open("vt3-1-unseeded", tail),
        ] {
            assert!(msg.contains("requires `--answer`"), "names the flag: {msg}");
            assert!(
                !msg.contains("blank"),
                "and is the OMITTED refusal, not its blank sibling — the two cases \
                 are distinct and a shared message would hide (2): {msg}"
            );
        }
    }

    /// (2) EX-4 — the capture flag present but BLANK. Distinct from (1) and the
    /// case a naive implementation lets through: `plan_facet_edits` would treat
    /// `Text("")` as a clear and write green.
    #[test]
    fn vt3_2_a_blank_capture_flag_is_refused() {
        let tail = &["QUE-005", "answered", "--by", "david", "--answer", "   "];
        for msg in [
            settle_refused_leaving_bytes_intact("vt3-2", RecordKind::Question, 5, "open", tail),
            settle_refused_before_any_open("vt3-2-unseeded", tail),
        ] {
            assert!(
                msg.contains("`--answer` must not be blank"),
                "names the flag and why: {msg}"
            );
        }
    }

    /// (2b) EX-4 again, for the kind that has no capture at all. An assumption
    /// settles on `--by` ALONE, so a blank `--by` is the whole of its evidence
    /// gone — the same defect (1) and (2) name, at the only kind where the
    /// capture check cannot see it.
    #[test]
    fn vt3_2b_a_blank_actor_is_refused() {
        let tail = &["ASM-003", "validated", "--by", "  "];
        for msg in [
            settle_refused_leaving_bytes_intact("vt3-2b", RecordKind::Assumption, 3, "held", tail),
            settle_refused_before_any_open("vt3-2b-unseeded", tail),
        ] {
            assert!(
                msg.contains("`--by` must not be blank"),
                "names the flag and why: {msg}"
            );
        }
    }

    /// (3) EX-5 — a foreign-kind state. `waived` is a constraint's; on a
    /// question it is out of vocabulary, and it dies in the check
    /// `set_record_status` shares (EN-2).
    #[test]
    fn vt3_3_a_foreign_kind_state_is_refused() {
        let tail = &["QUE-005", "waived", "--by", "david"];
        for msg in [
            settle_refused_leaving_bytes_intact("vt3-3", RecordKind::Question, 5, "open", tail),
            settle_refused_before_any_open("vt3-3-unseeded", tail),
        ] {
            assert!(
                msg.contains("is not a question status"),
                "the shared vocabulary refusal: {msg}"
            );
        }
    }

    /// (4) EX-3 / I5 — a state of the right kind that is not settleable.
    /// `accepted` IS a decision status, so it passes the vocabulary check and
    /// dies at the derived set. It must name the escape hatch.
    #[test]
    fn vt3_4_a_non_settleable_state_is_refused_and_names_the_escape_hatch() {
        let tail = &["DEC-007", "accepted", "--by", "david"];
        for msg in [
            settle_refused_leaving_bytes_intact("vt3-4", RecordKind::Decision, 7, "proposed", tail),
            settle_refused_before_any_open("vt3-4-unseeded", tail),
        ] {
            assert!(
                msg.contains("is not a settle transition"),
                "refused at the derived set: {msg}"
            );
            assert!(
                msg.contains("knowledge status"),
                "names the escape hatch: {msg}"
            );
        }
    }

    /// (5) EX-6 / D7 — a transition from a state to itself is not a transition.
    /// The remedy is `knowledge edit`, which keeps `answered_on` meaning *when
    /// it was answered* rather than when the command last ran.
    #[test]
    fn vt3_5_a_state_to_itself_transition_is_refused() {
        let msg = settle_refused_leaving_bytes_intact(
            "vt3-5",
            RecordKind::Question,
            5,
            "answered",
            &["QUE-005", "answered", "--by", "david", "--answer", "again"],
        );
        assert!(msg.contains("already `answered`"), "says the state: {msg}");
        assert!(
            msg.contains("knowledge edit question"),
            "names the amend verb (D7): {msg}"
        );
    }

    /// (5b) D-D — the ORDER of the two EX-6 checks, on the record that is both
    /// cases at once. `waived` is a settleable state AND a withdrawn one, so an
    /// already-waived constraint re-waived falls in both arms. State-to-itself
    /// goes first because its remedy is the more actionable of the two.
    #[test]
    fn vt3_5b_the_overlapping_case_gets_the_more_precise_remedy() {
        let msg = settle_refused_leaving_bytes_intact(
            "vt3-5b",
            RecordKind::Constraint,
            12,
            "waived",
            &[
                "CON-012",
                "waived",
                "--by",
                "david",
                "--waiver-reason",
                "again",
            ],
        );
        assert!(
            msg.contains("already `waived`") && msg.contains("knowledge edit constraint"),
            "the state-to-itself arm, not the vaguer withdrawn one: {msg}"
        );
    }

    /// (6) EX-6 — a withdrawn record, refused by REUSING `is_withdrawn` rather
    /// than a second list. The intended consequence, worth stating: an
    /// already-`invalidated` assumption cannot be settled to `validated`;
    /// `knowledge status` remains the correction path.
    #[test]
    fn vt3_6_a_withdrawn_record_is_refused() {
        let msg = settle_refused_leaving_bytes_intact(
            "vt3-6",
            RecordKind::Assumption,
            3,
            "invalidated",
            &["ASM-003", "validated", "--by", "david"],
        );
        assert!(msg.contains("ASM-003"), "names the record: {msg}");
        assert!(msg.contains("invalidated"), "names the status: {msg}");
        assert!(
            msg.contains("knowledge status"),
            "names the correction path: {msg}"
        );
    }

    /// The seventh refusal the sheet's `if` asks for: a capture flag that is
    /// not THIS settlement's. `--answer` on a constraint's waiver names the
    /// flag that would have worked.
    #[test]
    fn vt3_a_foreign_capture_flag_is_refused_naming_the_right_one() {
        let msg = settle_refused_leaving_bytes_intact(
            "vt3-cross",
            RecordKind::Constraint,
            12,
            "active",
            &["CON-012", "waived", "--by", "david", "--answer", "nope"],
        );
        assert!(msg.contains("--answer"), "names the wrong flag: {msg}");
        assert!(
            msg.contains("--waiver-reason"),
            "names the right one: {msg}"
        );
    }

    /// D3's oracle, one tier over: every `Settlement.captures` name has a
    /// declared `--<kebab>` flag on the settle command, so a fifth settlement
    /// cannot ship unreachable from argv.
    #[test]
    fn every_captured_field_has_a_declared_settle_flag() {
        let settle = built_knowledge_verb("settle");
        let longs: BTreeSet<&str> = settle
            .get_arguments()
            .filter_map(clap::Arg::get_long)
            .collect();
        assert!(longs.contains("by"), "`--by` is declared: {longs:?}");
        for kind in RecordKind::ALL {
            for settlement in settlements(kind) {
                if let Some(field) = settlement.captures {
                    assert!(
                        longs.contains(kebab(field).as_str()),
                        "{}/{} captures `{field}` but `--{}` is undeclared: {longs:?}",
                        kind.as_str(),
                        settlement.state,
                        kebab(field)
                    );
                }
            }
        }
    }

    // -------------------------------------------------------------------
    // PHASE-02 (SL-246): KnowledgeLevel — VT-2.
    // -------------------------------------------------------------------

    #[test]
    fn knowledge_level_default_is_skip() {
        assert_eq!(KnowledgeLevel::default(), KnowledgeLevel::Skip);
    }

    #[test]
    fn knowledge_level_as_str_covers_all_three_variants() {
        assert_eq!(KnowledgeLevel::Skip.as_str(), "skip");
        assert_eq!(KnowledgeLevel::Facets.as_str(), "facets");
        assert_eq!(KnowledgeLevel::Full.as_str(), "full");
    }

    // -------------------------------------------------------------------
    // PHASE-04 (SL-246) T1: KnowledgeLevel's CLI parse + display (EX-1, STD-001).
    // -------------------------------------------------------------------

    #[test]
    fn knowledge_level_round_trips_as_str_through_from_str_for_every_variant() {
        use std::str::FromStr;
        for level in KnowledgeLevel::ALL {
            let parsed = KnowledgeLevel::from_str(level.as_str())
                .unwrap_or_else(|e| panic!("{} should parse: {e}", level.as_str()));
            assert_eq!(parsed, level, "round-trip for {}", level.as_str());
            // Display delegates to as_str (clap's default_value_t requirement).
            assert_eq!(parsed.to_string(), level.as_str());
        }
    }

    #[test]
    fn knowledge_level_from_str_on_an_unknown_token_names_the_three_levels() {
        use std::str::FromStr;
        let err = KnowledgeLevel::from_str("bogus").expect_err("bogus must not parse");
        let msg = err.to_string();
        assert!(msg.contains("skip"), "names skip: {msg}");
        assert!(msg.contains("facets"), "names facets: {msg}");
        assert!(msg.contains("full"), "names full: {msg}");
    }

    // -------------------------------------------------------------------
    // PHASE-03 (SL-246) T1: the blank predicate and the state reader.
    // -------------------------------------------------------------------

    /// Ruling 1's third mandated name. ONE input read TWO ways in the same test
    /// (`mem_019fe872ab8b7672946494c88aabb8c0`): the widening says an empty list
    /// is blank, and PHASE-01 `EX-7` says the very same value still serialises as
    /// `[]`. Both readings of the same bytes, so the reading is the only variable.
    #[test]
    fn an_empty_list_field_counts_as_blank_but_still_serialises_as_an_empty_array() {
        // the widening: an empty list is blank, a populated one is not.
        assert!(
            FacetValue::List(Vec::new()).is_blank(),
            "an empty list carries nothing a reader could act on"
        );
        assert!(FacetValue::Absent.is_blank(), "an absent field is blank");
        assert!(
            !FacetValue::List(vec!["a".to_string()]).is_blank(),
            "a populated list is not blank"
        );
        assert!(
            !FacetValue::Text("x".to_string()).is_blank(),
            "present text is not blank"
        );

        // PHASE-01 EX-7's guard, on the SAME value: `List([])` is still `[]`, not
        // `null`, on the JSON arm — the widening did not touch what the value MEANS.
        let facet = RecordFacet::Constraint(ConstraintFacet::default());
        let json = facet_json(&facet, TierFilter::All);
        assert_eq!(
            json.get("applies_to"),
            Some(&serde_json::json!([])),
            "the blank predicate must not move an empty list to null (PHASE-01 EX-7)"
        );
        assert_eq!(
            json.get("statement"),
            Some(&serde_json::Value::Null),
            "an absent text field is still null"
        );
        // and the same value, read through the predicate, is blank.
        let kept = facet_field_values(&facet, TierFilter::All);
        assert!(
            kept.iter().all(|field| field.value.is_blank()),
            "a default constraint facet is entirely blank"
        );
        assert!(!kept.is_empty(), "the verdict was reached over real fields");
    }

    // -------------------------------------------------------------------
    // PHASE-03 (SL-246) T1b: `facet_state` reads by-design off the UNFILTERED
    // table, and tests it FIRST.
    // -------------------------------------------------------------------

    /// A shipped-scaffold record on disk, read back — the REAL default state, not a
    /// hand-built approximation of it.
    fn scaffolded(root: &Path, kind: RecordKind, id: u32) -> KnowledgeRecord {
        seed_from_template(root, kind, id);
        read_record(root, kind, id).expect("the seeded scaffold reads back")
    }

    /// One `SelectedRecord` for `kind`/`id`, with a caption the assertions can find.
    fn picked(kind: RecordKind, id: u32) -> SelectedRecord {
        SelectedRecord {
            reference: kind.canonical_id(id),
            caption: "shaped_by".to_string(),
        }
    }

    #[test]
    fn facet_state_reads_by_design_off_the_unfiltered_table_for_every_kind() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for (index, kind) in RecordKind::ALL.into_iter().enumerate() {
            let id = u32::try_from(index).unwrap() + 1;
            let record = scaffolded(root, kind, id);
            let kept = facet_field_values(&record.facet, TierFilter::All);
            let state = facet_state(kind, &kept);
            if matches!(kind, RecordKind::Concept) {
                assert!(
                    facet_fields(kind).is_empty(),
                    "CPT is the only kind whose table is empty before filtering"
                );
                assert_eq!(
                    state,
                    FacetState::ByDesign,
                    "{} has no facet by design",
                    kind.as_str()
                );
            } else {
                // mem_019fe9b7500f74c1ad80e90d974ab880: assert the verdict AND the
                // size of the evidence it was reached over — `all()` over an empty
                // set is vacuously true, so a mis-seeded fixture would pass here for
                // entirely the wrong reason.
                assert!(
                    !kept.is_empty(),
                    "{}'s unfilled verdict must be reached over real fields",
                    kind.as_str()
                );
                assert_eq!(
                    state,
                    FacetState::Unfilled,
                    "a scaffolded {} is unfilled, not by-design",
                    kind.as_str()
                );
            }
        }
    }

    /// The ORDER of `facet_state`'s two tests, discriminated: `facet_fields(Evidence)`
    /// has no `Argument` rows, so under `Only(Argument)` the FILTERED set is empty
    /// while the table is not. A by-design test sited after the filter would call an
    /// `EVD` "no facet by design", which is a lie.
    #[test]
    fn a_tier_that_keeps_nothing_is_unfilled_not_by_design() {
        let tmp = tempfile::tempdir().unwrap();
        let record = scaffolded(tmp.path(), RecordKind::Evidence, 1);
        let kept = facet_field_values(&record.facet, TierFilter::Only(Tier::Argument));
        assert!(
            kept.is_empty(),
            "EVD has no Argument rows, so the filtered set is empty"
        );
        assert!(
            !facet_fields(RecordKind::Evidence).is_empty(),
            "but its unfiltered table is not"
        );
        assert_eq!(
            facet_state(RecordKind::Evidence, &kept),
            FacetState::Unfilled,
            "by-design is decided on the UNFILTERED table, never the kept set"
        );
    }

    // -------------------------------------------------------------------
    // PHASE-03 (SL-246) T2: the three marker strings — one definition each,
    // shared verbatim by both arms.
    // -------------------------------------------------------------------

    #[test]
    fn the_three_markers_are_spelled_exactly_once_each() {
        // decimal KB, one decimal place: DEC-149 measured QUE-206's 6744-byte body
        // as `6.7 KB`. The binary divisor would say `6.6`.
        assert_eq!(prose_size(6744), "6.7 KB");
        assert_eq!(prose_size(0), "0.0 KB");

        let unfilled = unfilled_facet_marker("QUE-206", 6744);
        assert_eq!(
            unfilled,
            "(no facet recorded — 6.7 KB of prose: doctrine knowledge show QUE-206)"
        );
        assert_eq!(
            FACET_BY_DESIGN_MARKER,
            "(no facet by design — a concept rides its prose body)"
        );
        let err = anyhow::anyhow!("record not found at /corpus/question/140/record-140.toml");
        let unreadable = unreadable_marker(&err);
        assert_eq!(
            unreadable,
            "(unreadable: record not found at /corpus/question/140/record-140.toml)"
        );
        // STD-003: names both the reason and the path, on ONE line — a newline inside
        // a marker would break the block.
        assert!(!unreadable.contains('\n'));
        assert!(!unfilled.contains('\n'));
        assert!(!FACET_BY_DESIGN_MARKER.contains('\n'));

        // DEC-149: three DISTINCT markers, never shared wording.
        assert_ne!(unfilled, FACET_BY_DESIGN_MARKER);
        assert_ne!(unfilled, unreadable);
        assert_ne!(FACET_BY_DESIGN_MARKER, unreadable);
    }

    /// A-2 / D-e, pinned rather than inferred: the byte count the size hint is taken
    /// from is `record.body.len()`, and that equals the `.md` file's own size — so the
    /// hint a real record renders is the file's decimal-KB size.
    #[test]
    fn the_prose_size_hint_is_taken_from_the_bodys_own_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        seed_from_template(root, RecordKind::Question, 206);
        let md = root
            .join(RecordKind::Question.kind().dir)
            .join("206")
            .join("record-206.md");
        let on_disk = std::fs::metadata(&md).unwrap().len();
        let record = read_record(root, RecordKind::Question, 206).unwrap();
        assert_eq!(
            u64::try_from(record.body.len()).unwrap(),
            on_disk,
            "read_record must not strip the body, or the size hint would be a lie"
        );
        assert!(on_disk > 0, "the body the hint describes is non-empty");
    }

    // -------------------------------------------------------------------
    // PHASE-03 (SL-246) T3 / T5: the per-record producers — EX-1 totality.
    // -------------------------------------------------------------------

    const EVERY_LEVEL: [KnowledgeLevel; 3] = [
        KnowledgeLevel::Skip,
        KnowledgeLevel::Facets,
        KnowledgeLevel::Full,
    ];

    #[test]
    fn the_per_record_producers_are_total_and_never_empty_at_every_level() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        seed_from_template(root, RecordKind::Decision, 7);
        let selected = picked(RecordKind::Decision, 7);
        for level in EVERY_LEVEL {
            let text = render_record(root, &selected, level);
            assert!(
                !text.is_empty(),
                "render_record is never empty at {}",
                level.as_str()
            );
            assert!(
                text.contains("DEC-007"),
                "every entry names its record at {}",
                level.as_str()
            );
            assert!(
                text.contains("shaped_by"),
                "every entry names its caption at {}",
                level.as_str()
            );
            let value = record_value(root, &selected, level);
            assert!(
                value.is_object(),
                "record_value is an object at {}",
                level.as_str()
            );
            assert!(
                !value.as_object().unwrap().is_empty(),
                "record_value is never an empty object at {}",
                level.as_str()
            );
        }
    }

    #[test]
    fn an_unreadable_record_is_disclosed_by_reason_and_path_on_both_arms() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        // nothing seeded: the read fails.
        let selected = picked(RecordKind::Question, 140);
        for level in [KnowledgeLevel::Facets, KnowledgeLevel::Full] {
            let text = render_record(root, &selected, level);
            assert!(
                text.contains("(unreadable: record not found at"),
                "the text arm discloses the reason at {}: {text}",
                level.as_str()
            );
            assert!(
                text.contains("record-140.toml"),
                "and the path at {}: {text}",
                level.as_str()
            );
            assert!(
                text.contains("QUE-140"),
                "and still names the record at {}: {text}",
                level.as_str()
            );

            let value = record_value(root, &selected, level);
            let marker = value
                .pointer("/facet/marker")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            assert!(
                marker.starts_with("(unreadable: record not found at"),
                "the JSON arm carries the same marker inside `facet` at {}: {value}",
                level.as_str()
            );
            assert!(marker.contains("record-140.toml"));
            assert_eq!(
                value.get("reference").and_then(serde_json::Value::as_str),
                Some("QUE-140"),
                "an unreadable entry still names the record it could not read"
            );
        }
    }

    /// D-d: a reference that will not even resolve routes to the SAME unreadable
    /// marker, never a silent skip and never a propagated `Err` (STD-003, EX-1).
    #[test]
    fn a_reference_that_does_not_resolve_is_disclosed_not_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let selected = SelectedRecord {
            reference: "NOPE-1".to_string(),
            caption: "shaped_by".to_string(),
        };
        let text = render_record(tmp.path(), &selected, KnowledgeLevel::Facets);
        assert!(text.contains("(unreadable:"), "{text}");
        assert!(text.contains("NOPE-1"), "{text}");
        let value = record_value(tmp.path(), &selected, KnowledgeLevel::Facets);
        assert!(value.pointer("/facet/marker").is_some(), "{value}");
    }

    #[test]
    fn a_full_entry_is_exactly_show_values_keys_plus_caption() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        // a CPT, so a MARKER is present in the facet slot — the point of the test is
        // that a marker bolts NOTHING onto the payload (EX-3, the F-23 fix).
        let record = scaffolded(root, RecordKind::Concept, 3);
        let selected = picked(RecordKind::Concept, 3);
        let entry = record_value(root, &selected, KnowledgeLevel::Full);

        let mut expected: BTreeSet<String> = show_value(&record, true)
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        expected.insert("caption".to_string());
        let actual: BTreeSet<String> = entry.as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            actual, expected,
            "a Full entry is show_value's keys plus caption, and NOTHING else"
        );
        assert!(
            !actual.contains("marker"),
            "the marker is never a sibling key — it is written over the facet slot"
        );
        assert!(
            !actual.contains("reference"),
            "show_value's `id` already carries the reference at Full"
        );
        assert_eq!(
            entry
                .pointer("/facet/marker")
                .and_then(serde_json::Value::as_str),
            Some(FACET_BY_DESIGN_MARKER),
            "the marker rides INSIDE facet, in place of the field object: {entry}"
        );
    }

    #[test]
    fn a_facets_entry_is_exactly_reference_caption_and_facet() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        seed_from_template(root, RecordKind::Decision, 7);
        let entry = record_value(
            root,
            &picked(RecordKind::Decision, 7),
            KnowledgeLevel::Facets,
        );
        let keys: BTreeSet<String> = entry.as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            keys,
            ["caption", "facet", "reference"]
                .into_iter()
                .map(String::from)
                .collect::<BTreeSet<String>>()
        );
        // and at Skip, the identity ONLY — two keys, no facet.
        let skipped = record_value(root, &picked(RecordKind::Decision, 7), KnowledgeLevel::Skip);
        let skip_keys: BTreeSet<String> = skipped.as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            skip_keys,
            ["caption", "reference"]
                .into_iter()
                .map(String::from)
                .collect::<BTreeSet<String>>()
        );
    }

    // -------------------------------------------------------------------
    // PHASE-03 (SL-246) T6: VT-2's two mandated marker tests. Each reads ONE
    // fixture TWO ways in the SAME test — text and JSON — at BOTH levels
    // (mem_019fe872ab8b7672946494c88aabb8c0, R-a).
    // -------------------------------------------------------------------

    /// The marker a text-arm entry carries, or `""`. Reads the rendered entry the way
    /// a reader would rather than re-deriving it.
    fn text_marker(rendered: &str) -> String {
        rendered
            .lines()
            .find(|line| line.starts_with("(no facet") || line.starts_with("(unreadable:"))
            .unwrap_or_default()
            .to_string()
    }

    /// The marker a JSON-arm entry carries inside `facet`, or `""`.
    fn json_marker(entry: &serde_json::Value) -> String {
        entry
            .pointer("/facet/marker")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string()
    }

    #[test]
    fn an_unfilled_facet_and_a_concept_render_different_markers() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        seed_from_template(root, RecordKind::Question, 206);
        seed_from_template(root, RecordKind::Concept, 9);
        let unfilled = picked(RecordKind::Question, 206);
        let concept = picked(RecordKind::Concept, 9);

        for level in [KnowledgeLevel::Facets, KnowledgeLevel::Full] {
            // the kept set the unfilled verdict was reached over is non-zero, so the
            // verdict is not vacuous (mem_019fe9b7500f74c1ad80e90d974ab880).
            let (tier, _) = level_reading(level).unwrap();
            let record = read_record(root, RecordKind::Question, 206).unwrap();
            assert!(!facet_field_values(&record.facet, tier).is_empty());

            let unfilled_text = text_marker(&render_record(root, &unfilled, level));
            let unfilled_json = json_marker(&record_value(root, &unfilled, level));
            let concept_text = text_marker(&render_record(root, &concept, level));
            let concept_json = json_marker(&record_value(root, &concept, level));

            // four renderings, one input each, at this level.
            assert!(
                unfilled_text.starts_with("(no facet recorded — "),
                "unfilled, text, {}: {unfilled_text}",
                level.as_str()
            );
            assert!(
                unfilled_text.contains("doctrine knowledge show QUE-206"),
                "the unfilled marker names the record: {unfilled_text}"
            );
            assert_eq!(
                concept_text,
                FACET_BY_DESIGN_MARKER,
                "concept, text, {}",
                level.as_str()
            );

            // both arms carry the SAME string for the same state, because one
            // function decides it (I6).
            assert_eq!(
                unfilled_json,
                unfilled_text,
                "both arms, {}",
                level.as_str()
            );
            assert_eq!(concept_json, concept_text, "both arms, {}", level.as_str());

            // and the two states are DIFFERENT strings, not merely both non-empty.
            assert_ne!(
                unfilled_text,
                concept_text,
                "DEC-149: distinct markers, never shared wording ({})",
                level.as_str()
            );
            assert_ne!(unfilled_json, concept_json, "{}", level.as_str());
        }
    }

    /// F-23's narrow witness: at `Full` the JSON entry is `show_value`'s payload, so
    /// the marker must appear as the value of `facet`; on the text arm it must sit
    /// inside the rendered metadata, above the prose body.
    #[test]
    fn a_concept_carries_the_by_design_marker_at_full_on_both_arms() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let record = scaffolded(root, RecordKind::Concept, 9);
        let concept = picked(RecordKind::Concept, 9);

        let text = render_record(root, &concept, KnowledgeLevel::Full);
        assert!(text.contains(FACET_BY_DESIGN_MARKER), "{text}");
        let marker_at = text.find(FACET_BY_DESIGN_MARKER).unwrap();
        let body_at = text.find(record.body.trim()).unwrap();
        assert!(
            marker_at < body_at,
            "the marker sits in the metadata, above the prose body: {text}"
        );

        let entry = record_value(root, &concept, KnowledgeLevel::Full);
        assert_eq!(
            entry
                .pointer("/facet/marker")
                .and_then(serde_json::Value::as_str),
            Some(FACET_BY_DESIGN_MARKER),
            "at Full the marker is the value of `facet`, not a sibling: {entry}"
        );
        assert_eq!(
            entry.get("caption").and_then(serde_json::Value::as_str),
            Some("shaped_by")
        );
    }

    // -------------------------------------------------------------------
    // PHASE-03 (SL-246) T7: Ruling 1's mandated coverage — the two kind/level
    // cases the NARROW (`Absent`-only) predicate misses.
    // -------------------------------------------------------------------

    #[test]
    fn an_unfilled_constraint_is_marked_unfilled_on_both_arms_at_both_levels() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        seed_from_template(root, RecordKind::Constraint, 4);
        let selected = picked(RecordKind::Constraint, 4);

        for level in [KnowledgeLevel::Facets, KnowledgeLevel::Full] {
            let (tier, _) = level_reading(level).unwrap();
            let record = read_record(root, RecordKind::Constraint, 4).unwrap();
            let kept = facet_field_values(&record.facet, tier);
            assert!(!kept.is_empty(), "the verdict is reached over real fields");
            // `applies_to` is a Tier::Deciding bare `Vec<String>`, so it survives BOTH
            // tiers as `List([])` and can never be `Absent` — this is exactly the case
            // the narrow predicate misses.
            assert!(
                kept.iter().any(|field| matches!(
                    (field.key, &field.value),
                    ("applies_to", FacetValue::List(items)) if items.is_empty()
                )),
                "a scaffolded CON keeps an empty-list field at {}",
                level.as_str()
            );

            let text = text_marker(&render_record(root, &selected, level));
            assert!(
                text.starts_with("(no facet recorded — "),
                "text arm, {}: got {text:?}",
                level.as_str()
            );
            assert!(
                text.contains("doctrine knowledge show CON-004"),
                "the UNFILLED marker, naming the record: {text}"
            );
            assert_ne!(
                text, FACET_BY_DESIGN_MARKER,
                "a CON has a facet — this is unfilled, not by-design"
            );
            assert_eq!(
                json_marker(&record_value(root, &selected, level)),
                text,
                "JSON arm, {}",
                level.as_str()
            );
        }
    }

    #[test]
    fn an_unfilled_decision_is_marked_unfilled_at_full_on_both_arms() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        seed_from_template(root, RecordKind::Decision, 5);
        let selected = picked(RecordKind::Decision, 5);

        // At Full the tier is `All`, so the survivors include `alternatives` and
        // `consequences` — both `Tier::Argument` bare `Vec<String>`, both `List([])`.
        let record = read_record(root, RecordKind::Decision, 5).unwrap();
        let kept = facet_field_values(&record.facet, TierFilter::All);
        assert!(!kept.is_empty());
        let empty_lists = kept
            .iter()
            .filter(|field| matches!(&field.value, FacetValue::List(items) if items.is_empty()))
            .count();
        assert_eq!(
            empty_lists, 2,
            "a scaffolded DEC keeps two empty-list fields at Full"
        );

        let text = text_marker(&render_record(root, &selected, KnowledgeLevel::Full));
        assert!(text.starts_with("(no facet recorded — "), "got {text:?}");
        assert!(text.contains("doctrine knowledge show DEC-005"), "{text}");
        assert_ne!(text, FACET_BY_DESIGN_MARKER);
        assert_eq!(
            json_marker(&record_value(root, &selected, KnowledgeLevel::Full)),
            text,
            "both arms carry the same marker at Full"
        );
    }

    // -------------------------------------------------------------------
    // PHASE-03 (SL-246) T8: the block producers — a MAP, with exactly two cases
    // outside it (EX-4, EX-5, I5).
    // -------------------------------------------------------------------

    #[test]
    fn the_block_is_a_map_so_an_unreadable_record_is_never_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        seed_from_template(root, RecordKind::Decision, 1);
        seed_from_template(root, RecordKind::Question, 2);
        // QUE-999 is NOT seeded: the one record a `filter_map` would silently drop.
        let selected = vec![
            picked(RecordKind::Decision, 1),
            picked(RecordKind::Question, 999),
            picked(RecordKind::Question, 2),
        ];

        for level in [KnowledgeLevel::Facets, KnowledgeLevel::Full] {
            let text = render_block(root, "SL-246", &selected, level);
            for reference in ["DEC-001", "QUE-999", "QUE-002"] {
                assert!(
                    text.contains(reference),
                    "{reference} survives the map at {}: {text}",
                    level.as_str()
                );
            }
            assert!(
                text.contains("(unreadable:"),
                "the unreadable record is DISCLOSED, not dropped (STD-003)"
            );

            let value = knowledge_value(root, &selected, level).unwrap();
            let entries = value.as_array().unwrap();
            assert_eq!(
                entries.len(),
                selected.len(),
                "N records in, N entries out at {}",
                level.as_str()
            );
            assert!(
                entries
                    .iter()
                    .all(|entry| !entry.is_null()
                        && entry.as_object().is_some_and(|o| !o.is_empty())),
                "no entry is empty at {}",
                level.as_str()
            );
        }
    }

    /// `Skip` reads NOTHING, discriminated by withholding an input only the reading
    /// path needs (`mem_019fe20c79d47da28cfb143c7ae21a2a`): the root cannot possibly
    /// be read, so SUCCESS is the evidence. An output assertion would still pass with
    /// the early return deleted.
    #[test]
    fn at_skip_the_block_producers_read_nothing_at_all() {
        let unreadable_root = Path::new("/nonexistent/there-is-no-corpus-here");
        let selected = vec![picked(RecordKind::Decision, 1)];
        assert_eq!(
            render_block(unreadable_root, "SL-246", &selected, KnowledgeLevel::Skip),
            "",
            "Skip returns the empty string having read nothing"
        );
        assert_eq!(
            knowledge_value(unreadable_root, &selected, KnowledgeLevel::Skip),
            None,
            "Skip omits the key entirely — no value for a caller to insert"
        );
    }

    #[test]
    fn an_empty_selection_says_so_rather_than_falling_silent() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for level in [KnowledgeLevel::Facets, KnowledgeLevel::Full] {
            assert_eq!(
                render_block(root, "SL-999", &[], level),
                "(no knowledge records point at SL-999)\n",
                "X1 names the subject it was asked about at {}",
                level.as_str()
            );
            assert_eq!(
                knowledge_value(root, &[], level),
                Some(serde_json::json!([])),
                "X1 on the JSON arm IS the empty array at {}",
                level.as_str()
            );
        }
    }

    /// EX-5: the two empties are distinct IN THE TYPE, so neither `"knowledge": null`
    /// nor `"knowledge": []` can arise at `Skip` — there is no `Value` to insert.
    #[test]
    fn skip_and_an_empty_selection_are_distinct_in_the_type() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let skip = knowledge_value(root, &[], KnowledgeLevel::Skip);
        let empty = knowledge_value(root, &[], KnowledgeLevel::Facets);
        assert_eq!(skip, None);
        assert_eq!(empty, Some(serde_json::json!([])));
        assert_ne!(skip, empty);
        // the caller's own `if let Some(..)` is what omits the key; there is nothing
        // it could insert at Skip, null included.
        let mut envelope = serde_json::Map::new();
        if let Some(block) = skip {
            envelope.insert("knowledge".to_owned(), block);
        }
        assert!(
            !envelope.contains_key("knowledge"),
            "Skip leaves the key absent, not null and not empty"
        );
    }

    // -------------------------------------------------------------------
    // PHASE-03 (SL-246) T9: I7 / EX-6 — nothing on this path writes.
    // -------------------------------------------------------------------

    /// Every file under `dir` as (path, bytes) — so a changed byte, a created file and
    /// a removed file are all one comparison.
    fn snapshot(dir: &Path) -> BTreeSet<(PathBuf, Vec<u8>)> {
        let mut out = BTreeSet::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(next) = stack.pop() {
            for entry in std::fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    out.insert((path.clone(), std::fs::read(&path).unwrap()));
                }
            }
        }
        out
    }

    #[test]
    fn the_composed_read_writes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for (index, kind) in RecordKind::ALL.into_iter().enumerate() {
            seed_from_template(root, kind, u32::try_from(index).unwrap() + 1);
        }
        let before = snapshot(root);
        // mem_019fe687859a7e73a06fc1b1881ff80b: an absence probe cannot tell "not
        // there" from "never looked", so pin that the tree it compares is non-empty.
        assert_eq!(
            before.len(),
            RecordKind::ALL.len() * 2,
            "toml + md per kind"
        );

        let readable: Vec<SelectedRecord> = RecordKind::ALL
            .into_iter()
            .enumerate()
            .map(|(index, kind)| picked(kind, u32::try_from(index).unwrap() + 1))
            .collect();
        let missing = vec![picked(RecordKind::Question, 999)];

        for level in EVERY_LEVEL {
            for selection in [readable.as_slice(), missing.as_slice(), &[]] {
                let _ = render_block(root, "SL-246", selection, level);
                let _ = knowledge_value(root, selection, level);
                for one in selection {
                    let _ = render_record(root, one, level);
                    let _ = record_value(root, one, level);
                }
            }
        }

        assert_eq!(
            snapshot(root),
            before,
            "the corpus is byte-identical, with no file created or removed (I7)"
        );
    }

    // -------------------------------------------------------------------
    // PHASE-03 (SL-246) T4: the addressable facet slot — behaviour preserved.
    // -------------------------------------------------------------------

    /// The extraction's behaviour-preservation gate at unit scope (the e2e goldens
    /// are the real one): `format_metadata` must pass exactly what the inlined line
    /// computed, so the slot it fills is the whole-facet render at `TierFilter::All`.
    #[test]
    fn format_metadata_fills_the_facet_slot_with_the_whole_facet_render() {
        let tmp = tempfile::tempdir().unwrap();
        let record = scaffolded(tmp.path(), RecordKind::Decision, 1);
        assert_eq!(
            format_metadata(&record),
            format_metadata_with_facet(&record, &format_facet(&record.facet, TierFilter::All))
        );
        // and the slot is addressed by NAME, not by index: a record with tags shifts
        // the facet element's position, and the substitution must not care.
        let mut tagged = record.clone();
        tagged.tags = vec!["a".to_string()];
        let slot = "\nSLOT\n";
        assert!(
            format_metadata_with_facet(&tagged, slot).contains(&slot.to_string()),
            "the named slot survives a tags push above it"
        );
        assert!(format_metadata_with_facet(&record, slot).contains(&slot.to_string()));
    }
}
