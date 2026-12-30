// SPDX-License-Identifier: GPL-3.0-only
//! `doctrine vocabulary` — the authoring rules in one read (IMP-539).
//!
//! A pure projection of the tables the write paths already enforce:
//! `relation::RELATION_RULES`, the supersession matrix, the `needs`/`after` gates,
//! and `knowledge`'s fields, statuses and settlements. Nothing here restates a
//! rule, so the listing cannot disagree with what a write accepts.

use std::fmt::Write as _;
use std::io::Write as _;

use serde::Serialize;

use crate::kinds::{ADMISSIBLE_DEP_TARGETS, ALL_KINDS, BACKLOG, GOV, RECORD, WORK_LIKE};
use crate::knowledge::{FieldShape, RecordKind, facet_fields, settlements, statuses};
use crate::listing::{Column, ColumnPaint, RenderOpts, render_columns};
use crate::relation::{RELATION_RULES, RelationLabel, RelationRule, TargetSpec, authoring_command};

/// The kind groups a listing abbreviates, with the name each is printed under.
const GROUPS: &[(&str, &[&str])] = &[
    ("RECORD", RECORD),
    ("BACKLOG", BACKLOG),
    ("GOVERNANCE", GOV),
];

/// `doctrine vocabulary [KIND] [--to KIND] [--json]`.
#[derive(clap::Args)]
pub(crate) struct VocabularyArgs {
    /// Show only this kind: its fields, and the edges it can author (e.g. `EVD`).
    #[arg(value_parser = parse_kind)]
    kind: Option<&'static str>,
    /// Show only edges that may point at this kind (e.g. `DEC`).
    #[arg(long, value_parser = parse_kind, requires = "kind")]
    to: Option<&'static str>,
    /// Emit JSON, with kind groups expanded.
    #[arg(long)]
    json: bool,
}

/// A kind prefix in any case, resolved to its canonical spelling.
fn parse_kind(raw: &str) -> Result<&'static str, String> {
    ALL_KINDS
        .iter()
        .copied()
        .find(|prefix| prefix.eq_ignore_ascii_case(raw))
        .ok_or_else(|| format!("expected a kind prefix, one of: {}", ALL_KINDS.join(", ")))
}

/// What an edge may point at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Targets {
    Kinds(Vec<&'static str>),
    SameKind,
    AnyKind,
    FreeText,
}

impl Targets {
    fn admits(&self, source: &str, target: &str) -> bool {
        match *self {
            Targets::Kinds(ref kinds) => kinds.contains(&target),
            Targets::SameKind => source == target,
            Targets::AnyKind => true,
            Targets::FreeText => false,
        }
    }
}

/// One authorable edge: a set of sources sharing one set of targets.
#[derive(Debug, Serialize)]
struct Edge {
    label: &'static str,
    role: Option<&'static str>,
    sources: Vec<&'static str>,
    targets: Targets,
    /// The `doctrine` command that writes it, with the role flag it needs.
    command: String,
    /// The name it is listed under when the target is inspected.
    inbound: &'static str,
    meaning: &'static str,
}

impl Edge {
    /// Whether `doctrine link` writes it, rather than a command of its own.
    fn by_link(&self) -> bool {
        self.command.starts_with("link")
    }
}

/// How a field's value is written.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Shape {
    Text,
    Date,
    List,
    Closed,
}

#[derive(Debug, Serialize)]
struct Field {
    name: &'static str,
    shape: Shape,
    /// The legal values, when the field is a closed set.
    values: Option<&'static [&'static str]>,
    meaning: &'static str,
}

#[derive(Debug, Serialize)]
struct Settles {
    state: &'static str,
    /// The field that must be given along with `--by`.
    requires: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct Record {
    prefix: &'static str,
    kind: &'static str,
    meaning: &'static str,
    /// The first is the state a new record starts in.
    statuses: &'static [&'static str],
    fields: Vec<Field>,
    settles: Vec<Settles>,
}

#[derive(Debug, Serialize)]
struct Vocabulary {
    records: Vec<Record>,
    edges: Vec<Edge>,
}

fn record_kind(prefix: &str) -> Option<RecordKind> {
    RecordKind::ALL
        .into_iter()
        .find(|kind| kind.prefix() == prefix)
}

/// The record kinds `source` may supersede. `RELATION_RULES` admits every record
/// pair; the supersede command applies this narrower matrix, so the listing must.
fn supersedable_records(source: &str) -> Vec<&'static str> {
    let Some(new) = record_kind(source) else {
        return Vec::new();
    };
    RecordKind::ALL
        .into_iter()
        .filter(|old| crate::supersede::validate_matrix(new, *old))
        .map(RecordKind::prefix)
        .collect()
}

fn targets_of(rule: &RelationRule, source: &str) -> Targets {
    if rule.label == RelationLabel::Supersedes && RECORD.contains(&source) {
        return Targets::Kinds(supersedable_records(source));
    }
    match rule.target {
        TargetSpec::Kinds(kinds) => Targets::Kinds(kinds.to_vec()),
        TargetSpec::SameKind => Targets::SameKind,
        TargetSpec::AnyNumbered => Targets::AnyKind,
        TargetSpec::Unvalidated => Targets::FreeText,
    }
}

/// A rule's edges: its sources, grouped by the targets each may reach. A source
/// that can reach nothing is left out.
fn edges_of(rule: &'static RelationRule) -> Vec<Edge> {
    let mut edges: Vec<Edge> = Vec::new();
    for source in rule.sources {
        let targets = targets_of(rule, source);
        if targets == Targets::Kinds(Vec::new()) {
            continue;
        }
        if let Some(edge) = edges.iter_mut().find(|edge| edge.targets == targets) {
            edge.sources.push(source);
            continue;
        }
        edges.push(Edge {
            label: rule.label.name(),
            role: rule.role.map(crate::relation::Role::name),
            sources: vec![source],
            targets,
            command: match rule.role {
                Some(role) => format!("{} --role {}", authoring_command(rule), role.name()),
                None => authoring_command(rule).to_string(),
            },
            inbound: rule.inbound_name,
            meaning: rule.meaning,
        });
    }
    edges
}

/// `needs` and `after`, which are stored apart from relations and so have no
/// `RELATION_RULES` row.
fn ordering_edges() -> [Edge; 2] {
    let edge = |label: &'static str, inbound, meaning| Edge {
        label,
        role: None,
        sources: WORK_LIKE.to_vec(),
        targets: Targets::Kinds(ADMISSIBLE_DEP_TARGETS.to_vec()),
        command: String::from(label),
        inbound,
        meaning,
    };
    [
        edge(
            "needs",
            "blocking",
            "The source is blocked until the target is settled.",
        ),
        edge(
            "after",
            "",
            "The source is better done after the target; not a block.",
        ),
    ]
}

fn record_of(kind: RecordKind) -> Record {
    Record {
        prefix: kind.prefix(),
        kind: kind.as_str(),
        meaning: kind.meaning(),
        statuses: statuses(kind),
        fields: facet_fields(kind)
            .iter()
            .map(|row| Field {
                name: row.name,
                shape: match row.shape {
                    FieldShape::Text => Shape::Text,
                    FieldShape::Date => Shape::Date,
                    FieldShape::List => Shape::List,
                    FieldShape::Closed(_) => Shape::Closed,
                },
                values: match row.shape {
                    FieldShape::Closed(known) => Some(known),
                    FieldShape::Text | FieldShape::Date | FieldShape::List => None,
                },
                meaning: row.meaning,
            })
            .collect(),
        settles: settlements(kind)
            .iter()
            .map(|settlement| Settles {
                state: settlement.state,
                requires: settlement.captures,
            })
            .collect(),
    }
}

/// The vocabulary, narrowed to what `source` owns and to edges reaching `target`.
fn vocabulary(source: Option<&'static str>, target: Option<&'static str>) -> Vocabulary {
    let mut edges: Vec<Edge> = RELATION_RULES
        .iter()
        .flat_map(edges_of)
        .chain(ordering_edges())
        .collect();
    if let Some(source) = source {
        edges.retain(|edge| {
            edge.sources.contains(&source)
                && target.is_none_or(|target| edge.targets.admits(source, target))
        });
        for edge in &mut edges {
            edge.sources = vec![source];
            if let Some(target) = target {
                edge.targets = Targets::Kinds(vec![target]);
            }
        }
    }
    // A pair query asks only about edges.
    let records = match (source, target) {
        (_, Some(_)) => Vec::new(),
        (Some(source), None) => record_kind(source).map(record_of).into_iter().collect(),
        (None, None) => RecordKind::ALL.into_iter().map(record_of).collect(),
    };
    Vocabulary { records, edges }
}

/// The edges legal from `source` to `target`, for a refused `link` to print (IMP-508).
/// `None` when `link` writes the attempted label and role: something else was wrong.
pub(crate) fn alternatives(
    source: &'static str,
    target: &'static str,
    label: &str,
    role: Option<&str>,
) -> Option<String> {
    let edges = vocabulary(Some(source), Some(target)).edges;
    if edges
        .iter()
        .any(|edge| edge.by_link() && edge.label == label && edge.role == role)
    {
        return None;
    }
    if edges.is_empty() {
        return Some(format!("No legal edge from {source} to {target}."));
    }
    let named: Vec<(String, &Edge)> = edges
        .iter()
        .map(|edge| {
            let name = match edge.role {
                Some(refinement) => format!("{} --role {refinement}", edge.label),
                None => edge.label.to_string(),
            };
            (name, edge)
        })
        .collect();
    let width = named.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    let lines = named.iter().map(|(name, edge)| {
        let line = format!("\n  {name:width$}  {}", edge.meaning);
        if edge.by_link() {
            line
        } else {
            format!("{line} (doctrine {})", edge.command)
        }
    });
    Some(format!(
        "Legal from {source} to {target}:{}",
        lines.collect::<String>()
    ))
}

/// Kinds in the given order, with each complete group replaced by its name.
fn abbreviate(given: &[&'static str]) -> String {
    let mut rest = given.to_vec();
    let mut names: Vec<&str> = Vec::new();
    for (name, members) in GROUPS {
        if members.iter().all(|kind| rest.contains(kind)) {
            rest.retain(|kind| !members.contains(kind));
            names.push(name);
        }
    }
    rest.extend(names);
    rest.join(" ")
}

fn targets_text(targets: &Targets) -> String {
    match *targets {
        Targets::Kinds(ref kinds) => abbreviate(kinds),
        Targets::SameKind => "same kind".to_string(),
        Targets::AnyKind => "any kind".to_string(),
        Targets::FreeText => "free text".to_string(),
    }
}

fn plain(name: &'static str, cell: fn(&Edge) -> String) -> Column<Edge> {
    Column {
        name,
        header: name,
        cell,
        paint: ColumnPaint::None,
    }
}

fn render_record(out: &mut String, record: &Record) -> std::fmt::Result {
    writeln!(
        out,
        "{} ({}): {}",
        record.prefix, record.kind, record.meaning
    )?;
    writeln!(out, "  statuses: {}", record.statuses.join(", "))?;
    for field in &record.fields {
        write!(out, "  {}: {}", field.name, field.meaning)?;
        match field.shape {
            Shape::List => write!(out, " A list.")?,
            Shape::Date => write!(out, " YYYY-MM-DD.")?,
            Shape::Text | Shape::Closed => {}
        }
        if let Some(values) = field.values {
            write!(out, " One of: {}.", values.join(", "))?;
        }
        writeln!(out)?;
    }
    for settles in &record.settles {
        let state = settles.state;
        write!(
            out,
            "  settle {state}: sets the status, {state}_by (--by) and {state}_on (--on, default today)"
        )?;
        match settles.requires {
            Some(field) => writeln!(out, "; requires {field}")?,
            None => writeln!(out)?,
        }
    }
    writeln!(out)
}

fn render(vocabulary: &Vocabulary, opts: RenderOpts) -> Result<String, std::fmt::Error> {
    let mut out = String::new();
    for record in &vocabulary.records {
        render_record(&mut out, record)?;
    }
    if vocabulary.edges.is_empty() {
        writeln!(out, "No legal edges.")?;
        return Ok(out);
    }
    let columns = [
        plain("label", |edge| edge.label.to_string()),
        plain("role", |edge| edge.role.unwrap_or_default().to_string()),
        plain("from", |edge| abbreviate(&edge.sources)),
        plain("to", |edge| targets_text(&edge.targets)),
        plain("command", |edge| edge.command.clone()),
        plain("inbound", |edge| edge.inbound.to_string()),
        plain("meaning", |edge| edge.meaning.to_string()),
    ];
    let table = render_columns(&vocabulary.edges, &columns.iter().collect::<Vec<_>>(), opts);
    out.push_str(&table);
    for (name, members) in GROUPS {
        if table.contains(name) {
            write!(out, "\n{name} = {}", members.join(" "))?;
        }
    }
    if !out.ends_with('\n') {
        writeln!(out)?;
    }
    Ok(out)
}

pub(crate) fn run(args: &VocabularyArgs, color: bool) -> anyhow::Result<()> {
    let vocabulary = vocabulary(args.kind, args.to);
    let text = if args.json {
        let mut value = serde_json::to_value(&vocabulary)?;
        if let Some(object) = value.as_object_mut() {
            object.insert("kind".to_string(), "vocabulary".into());
        }
        format!("{}\n", serde_json::to_string_pretty(&value)?)
    } else {
        render(
            &vocabulary,
            RenderOpts {
                color,
                term_width: crate::tty::stdout_terminal_width(),
            },
        )?
    };
    std::io::stdout().write_all(text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds;

    const PLAIN: RenderOpts = RenderOpts {
        color: false,
        term_width: None,
    };

    fn labels(
        source: &'static str,
        target: &'static str,
    ) -> Vec<(&'static str, Option<&'static str>)> {
        vocabulary(Some(source), Some(target))
            .edges
            .iter()
            .map(|edge| (edge.label, edge.role))
            .collect()
    }

    #[test]
    fn a_pair_lists_only_the_edges_legal_between_the_two_kinds() {
        assert_eq!(
            labels(kinds::DEC, kinds::QUE),
            [
                ("references", Some("concerns")),
                ("supersedes", None),
                ("shapes", None),
            ]
        );
        assert!(labels(kinds::EVD, kinds::HYP).contains(&("supports", None)));
        assert!(!labels(kinds::EVD, kinds::RFC).contains(&("supports", None)));
    }

    /// `link` and the listing must agree on every pair, or the listing sends an
    /// agent into the refusal it exists to prevent.
    #[test]
    fn every_link_edge_listed_is_one_the_link_gate_admits() {
        for source in ALL_KINDS {
            let kind = kinds::kind_by_prefix(source).unwrap().kind;
            for edge in vocabulary(Some(source), None).edges {
                let role = edge.role.and_then(crate::relation::Role::from_name);
                let gate = crate::relation::validate_link(kind, edge.label, role, None, None);
                if !edge.by_link() {
                    assert!(gate.is_err(), "{source} {} is link-writable", edge.label);
                    continue;
                }
                let rule = gate.unwrap();
                for target in ALL_KINDS {
                    if edge.targets != Targets::FreeText {
                        assert_eq!(
                            edge.targets.admits(source, target),
                            crate::relation::check_target_kind(rule, kind, target).is_ok(),
                            "{source} {} {target}",
                            edge.label
                        );
                    }
                }
            }
        }
    }

    /// The slice scaffold's worked `doctrine link` lines are commands an agent copies.
    #[test]
    fn link_examples_in_the_slice_template_are_legal() {
        let template = crate::install::asset_text("templates/slice.toml").unwrap();
        let mut seen = 0;
        for line in template.lines() {
            let Some((_, example)) = line.split_once("#   doctrine link ") else {
                continue;
            };
            let words: Vec<&str> = example.split_whitespace().collect();
            let (source, label, target, role) = match *words.as_slice() {
                [source, label, target] => (source, label, target, None),
                [source, label, target, "--role", role] => (source, label, target, Some(role)),
                _ => panic!("unrecognised example: {line}"),
            };
            let kind = |reference: &str| {
                parse_kind(reference.trim_end_matches("-NNN")).expect("a kind prefix")
            };
            assert!(
                labels(kind(source), kind(target)).contains(&(label, role)),
                "{line}"
            );
            seen += 1;
        }
        assert!(seen > 0, "the template shows at least one example");
    }

    #[test]
    fn record_supersession_follows_the_supersede_matrix() {
        let has = |source, target| labels(source, target).contains(&("supersedes", None));
        assert!(has(kinds::DEC, kinds::QUE));
        assert!(!has(kinds::QUE, kinds::DEC));
        assert!(!has(kinds::HYP, kinds::HYP), "a hypothesis is terminal");
    }

    #[test]
    fn ordering_edges_are_listed_with_their_own_commands() {
        let found = labels(kinds::IMP, kinds::DEC);
        assert!(found.contains(&("needs", None)) && found.contains(&("after", None)));
        assert!(!labels(kinds::DEC, kinds::IMP).contains(&("needs", None)));
    }

    #[test]
    fn a_kind_shows_its_own_fields_values_and_settlements() {
        let evidence = render(&vocabulary(Some(kinds::EVD), None), PLAIN).unwrap();
        assert!(evidence.contains("One of: inspection, experiment, reproduction, citation."));
        assert!(!evidence.contains("answered_on"));

        let question = render(&vocabulary(Some(kinds::QUE), None), PLAIN).unwrap();
        assert!(question.contains("answered_on: When it was answered"));
        assert!(question.contains("settle answered:"));
        assert!(question.contains("requires answer"));
    }

    #[test]
    fn complete_kind_groups_are_abbreviated_and_defined() {
        let all = render(&vocabulary(None, None), PLAIN).unwrap();
        assert!(all.contains("RECORD = ASM DEC QUE CON EVD HYP CPT"));
        assert_eq!(abbreviate(&[kinds::ADR, kinds::POL]), "ADR POL");
    }

    #[test]
    fn a_kind_is_accepted_in_any_case_and_refused_with_the_legal_set() {
        assert_eq!(parse_kind("evd"), Ok(kinds::EVD));
        assert!(parse_kind("nope").unwrap_err().contains("EVD"));
    }
}
