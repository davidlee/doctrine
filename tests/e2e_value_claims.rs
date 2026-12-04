// SPDX-License-Identifier: GPL-3.0-only
//! SL-220 PHASE-04 (design §4) — the value-claim capture verbs as BLACK-BOX CLI
//! behaviours: `value set` mints a session-of-one anchor, `value pin`'s TTY gate
//! refuses piped stdin naming the posture, and `value clear` tombstones the
//! active rows.
//!
//! The suite spawns the BUILT binary through `common::doctrine_cmd`
//! (`mem.pattern.testing.black-box-cli-golden`), which binds the child cwd to the
//! TEMPDIR and — the part that matters here — strips `DOCTRINE_WORKER`. These are
//! WRITE / operator-gated verbs, so a spawn that inherited a dispatch worker's env
//! would hit the worker-mode guard's refusal, masking the verb's own behaviour.
//! With the guard standing down, `value set|clear` write and `value pin`'s own TTY
//! gate is what refuses the piped stdin — exactly the surface under test.
//! (SL-254 PHASE-05: worker identity was a marker on the TREE, so the cwd was the
//! decisive half of that seam; under `DEC-207` it is the env.)

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::tests_outside_test_module,
    clippy::too_many_arguments,
    reason = "integration test: fail-fast unwrap/expect are idiomatic, test fns live at crate root by construction, and the session builder mirrors the wire fields positionally"
)]

use std::fs;
use std::path::Path;
use std::process::Output;

mod common;

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

/// A tempdir `root::find` resolves as a MARKERLESS project root (no worker
/// marker, so the guard resolves non-worker mode when the child cwd is here).
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), ".project", "");
    write(dir.path(), "doctrine.toml", "");
    dir
}

/// Seed a resolvable, value-bearing slice entity.
fn seed_slice(root: &Path, id: u32) {
    write(
        root,
        &format!(".doctrine/slice/{id:03}/slice-{id:03}.toml"),
        &format!(
            "id = {id}\nslug = \"s{id}\"\ntitle = \"Slice {id}\"\nstatus = \"accepted\"\n\
             created = \"2026-01-01\"\nupdated = \"2026-01-01\"\n"
        ),
    );
}

/// `doctrine <args...>` with the child cwd rooted in the markerless tempdir and
/// stdin left empty (so `.output()`'s null stdin is a non-TTY — the pin gate's
/// piped-stdin case).
fn run(root: &Path, args: &[&str]) -> Output {
    common::doctrine_cmd(root)
        .args(args)
        .output()
        .expect("spawn doctrine")
}

fn stdout(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).expect("utf8 stdout")
}
fn stderr(out: &Output) -> String {
    String::from_utf8(out.stderr.clone()).expect("utf8 stderr")
}
fn ok(out: &Output) -> String {
    assert!(out.status.success(), "stderr: {}", stderr(out));
    stdout(out)
}

/// The `.toml` session files under `.doctrine/comparisons/`, sorted.
fn session_files(root: &Path) -> Vec<std::path::PathBuf> {
    let dir = root.join(".doctrine/comparisons");
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort();
    files
}

// =============================================================================
// value set — the mint path
// =============================================================================

/// `value set` mints a session-of-one anchor stamped `value-anchor` / `value` /
/// `anchor` with the given magnitude and no pairwise payload.
#[test]
fn value_set_mints_a_session_of_one_anchor() {
    let dir = project();
    let root = dir.path();
    seed_slice(root, 118);

    ok(&run(
        root,
        &["value", "set", "SL-118", "42", "--rater", "human"],
    ));

    let files = session_files(root);
    assert_eq!(files.len(), 1, "one session file minted");
    let body = fs::read_to_string(&files[0]).unwrap();
    assert!(body.contains("frame = \"value-anchor\""), "{body}");
    assert!(body.contains("domain = \"value\""), "{body}");
    assert!(body.contains("form = \"anchor\""), "{body}");
    assert!(body.contains("magnitude = 42"), "{body}");
    assert!(body.contains("a = \"SL-118\""), "{body}");
    // Anchor rows carry no pairwise payload.
    assert!(!body.contains("\nb = "), "no `b` on an anchor row:\n{body}");
    assert!(
        !body.contains("response ="),
        "no response on an anchor:\n{body}"
    );
}

/// `--rater` is MANDATORY — omitting it is a parse-level refusal (no default
/// fabricates provenance), and nothing is written.
#[test]
fn value_set_requires_rater() {
    let dir = project();
    let root = dir.path();
    seed_slice(root, 118);

    let out = run(root, &["value", "set", "SL-118", "42"]);
    assert!(!out.status.success(), "missing --rater must fail");
    assert!(session_files(root).is_empty(), "nothing written");
}

/// D10: every invocation mints — two identical `value set`s yield TWO session
/// files (no idempotency guard).
#[test]
fn value_set_mints_every_invocation() {
    let dir = project();
    let root = dir.path();
    seed_slice(root, 118);

    ok(&run(
        root,
        &["value", "set", "SL-118", "7", "--rater", "human"],
    ));
    ok(&run(
        root,
        &["value", "set", "SL-118", "7", "--rater", "human"],
    ));
    assert_eq!(session_files(root).len(), 2, "two files (D10)");
}

/// A non-finite magnitude is refused at capture (mirrors `value::validate`).
#[test]
fn value_set_rejects_non_finite() {
    let dir = project();
    let root = dir.path();
    seed_slice(root, 118);

    let out = run(root, &["value", "set", "SL-118", "inf", "--rater", "human"]);
    assert!(!out.status.success(), "inf magnitude must fail");
    assert!(session_files(root).is_empty(), "nothing written");
}

// =============================================================================
// value pin — the D13 TTY gate
// =============================================================================

/// `value pin` refuses when stdin is not a TTY (the spawned child's stdin is
/// piped-empty), naming the interactive-operator posture — and writes nothing.
#[test]
fn value_pin_refuses_piped_stdin_naming_the_posture() {
    let dir = project();
    let root = dir.path();
    seed_slice(root, 118);

    let out = run(root, &["value", "pin", "SL-118", "6.5", "--by", "david"]);
    assert!(!out.status.success(), "piped-stdin pin must refuse");
    let err = stderr(&out);
    assert!(
        err.contains("interactive operator"),
        "names the posture: {err}"
    );
    assert!(err.contains("not a TTY"), "names the cause: {err}");
    assert!(session_files(root).is_empty(), "no row written on refusal");
}

// =============================================================================
// value clear — tombstone the active rows
// =============================================================================

/// `value clear` tombstones the active unlensed anchor rows on the subject
/// (append-only: a fresh session carrying the tombstone).
#[test]
fn value_clear_tombstones_active_rows() {
    let dir = project();
    let root = dir.path();
    seed_slice(root, 118);

    ok(&run(
        root,
        &["value", "set", "SL-118", "5", "--rater", "human"],
    ));
    let cleared = ok(&run(root, &["value", "clear", "SL-118"]));
    assert!(cleared.contains("value cleared: SL-118"), "{cleared}");

    // Append-only: the set file plus a new tombstone-carrying session.
    let files = session_files(root);
    assert_eq!(files.len(), 2, "set + clear sessions");
    let has_tombstone = files
        .iter()
        .any(|p| fs::read_to_string(p).unwrap().contains("[[tombstone]]"));
    assert!(has_tombstone, "a tombstone session was written");

    // A second clear is a no-op (nothing active remains).
    let again = ok(&run(root, &["value", "clear", "SL-118"]));
    assert!(again.contains("no value anchor to clear"), "{again}");
}

// =============================================================================
// SL-220 PHASE-06 — provenance rendering, end to end (§8.8)
// =============================================================================

/// `explain` needs the scope `.md` companion to resolve the slice into the
/// priority graph, so seed both tiers.
fn seed_explainable_slice(root: &Path, id: u32) {
    seed_slice(root, id);
    write(
        root,
        &format!(".doctrine/slice/{id:03}/slice-{id:03}.md"),
        "# Scope\n",
    );
}

/// A hand-authored value-anchor session (the wire shape `value set` mints),
/// optionally superseding a prior row by uid — the append-only supersession
/// path made explicit for the resolution round-trip tests.
fn write_value_session(
    root: &Path,
    file: &str,
    session_uid: &str,
    row_uid: &str,
    item: &str,
    magnitude: f64,
    by: &str,
    date: &str,
    supersedes: Option<&str>,
) {
    let supersedes_line =
        supersedes.map_or(String::new(), |uid| format!("supersedes = \"{uid}\"\n"));
    write(
        root,
        &format!(".doctrine/comparisons/{file}"),
        &format!(
            "schema = \"doctrine.comparison-session\"\nversion = 2\ntombstone = []\n\n\
             [session]\nuid = \"{session_uid}\"\ndate = \"{date}\"\n\n\
             [[judgement]]\nuid = \"{row_uid}\"\nseq = 0\na = \"{item}\"\n\
             domain = \"value\"\nframe = \"value-anchor\"\nform = \"anchor\"\n\
             magnitude = {magnitude}\n{supersedes_line}rater = \"human\"\nby = \"{by}\"\ndate = \"{date}\"\n"
        ),
    );
}

fn explain(root: &Path, id: &str) -> String {
    ok(&run(root, &["explain", id]))
}

/// §8.8 capture-to-scoring round trip: `value set` mints an anchor that the
/// resolver consumes, and `explain` renders the SL-220 PHASE-06 provenance line
/// — the human-claim shape with its attribution.
#[test]
fn value_set_then_explain_renders_human_claim_provenance() {
    let dir = project();
    let root = dir.path();
    seed_explainable_slice(root, 118);

    ok(&run(
        root,
        &[
            "value", "set", "SL-118", "6", "--rater", "human", "--by", "ada",
        ],
    ));

    let out = explain(root, "SL-118");
    assert!(
        out.contains("value 6.0 — human claim (ada,"),
        "explain renders the human-claim provenance line: {out}"
    );
}

/// §8.8 pin/claim wins + supersession resolves: a superseding anchor row (by
/// uid) retires the earlier claim, so `explain` re-sources the LATER magnitude
/// and attribution — the append-only demotion path.
#[test]
fn superseding_anchor_row_resolves_the_ladder() {
    let dir = project();
    let root = dir.path();
    seed_explainable_slice(root, 118);

    write_value_session(
        root,
        "a.toml",
        "00000000-0000-7000-8000-000000000001",
        "00000000-0000-7000-8000-0000000000a1",
        "SL-118",
        3.0,
        "ada",
        "2026-07-10",
        None,
    );
    write_value_session(
        root,
        "b.toml",
        "00000000-0000-7000-8000-000000000002",
        "00000000-0000-7000-8000-0000000000b1",
        "SL-118",
        8.0,
        "bo",
        "2026-07-11",
        Some("00000000-0000-7000-8000-0000000000a1"),
    );

    let out = explain(root, "SL-118");
    assert!(
        out.contains("value 8.0 — human claim (bo,"),
        "the superseding row wins the ladder: {out}"
    );
    assert!(
        !out.contains("value 3.0"),
        "the superseded claim is gone: {out}"
    );
}

/// §8.8 conflict surfaces: two CONCURRENT same-tier anchors that disagree
/// resolve to the multiset mean rendered as a CONTESTED claim (no single
/// author), never a silent latest-wins.
#[test]
fn concurrent_conflicting_claims_render_contested() {
    let dir = project();
    let root = dir.path();
    seed_explainable_slice(root, 118);

    write_value_session(
        root,
        "a.toml",
        "00000000-0000-7000-8000-000000000001",
        "00000000-0000-7000-8000-0000000000a1",
        "SL-118",
        4.0,
        "ada",
        "2026-07-10",
        None,
    );
    write_value_session(
        root,
        "b.toml",
        "00000000-0000-7000-8000-000000000002",
        "00000000-0000-7000-8000-0000000000b1",
        "SL-118",
        8.0,
        "bo",
        "2026-07-11",
        None,
    );

    let out = explain(root, "SL-118");
    assert!(
        out.contains("contested human claim") && out.contains("interval (4.0 ‥ 8.0)"),
        "concurrent disagreement renders the contested interval: {out}"
    );
}

/// §8.8 clear → tombstone → ladder falls through: once the sole anchor is
/// tombstoned, no claim evidence remains, so the value-source line is OMITTED
/// (never the scoring floor).
#[test]
fn clear_tombstones_then_ladder_falls_through_to_no_value_line() {
    let dir = project();
    let root = dir.path();
    seed_explainable_slice(root, 118);

    ok(&run(
        root,
        &[
            "value", "set", "SL-118", "5", "--rater", "human", "--by", "ada",
        ],
    ));
    ok(&run(root, &["value", "clear", "SL-118"]));

    let out = explain(root, "SL-118");
    assert!(
        !out.contains("value 5.0") && !out.contains("— human claim"),
        "the tombstoned claim leaves no value-source line: {out}"
    );
}

// =============================================================================
// SL-288 PHASE-06 — gauge disclosure on stderr (C-25, C-26, C-31, DEC-424)
// =============================================================================

/// A live slice with raw `extra` TOML appended (a `[[relation]]` row, say).
fn seed_live_slice(root: &Path, id: u32, extra: &str) {
    write(
        root,
        &format!(".doctrine/slice/{id:03}/slice-{id:03}.toml"),
        &format!(
            "id = {id}\nslug = \"s{id}\"\ntitle = \"Slice {id}\"\nstatus = \"started\"\n\
             created = \"2026-01-01\"\nupdated = \"2026-01-01\"\n[relationships]\n{extra}"
        ),
    );
    write(
        root,
        &format!(".doctrine/slice/{id:03}/slice-{id:03}.md"),
        "b\n",
    );
}

/// An entity directory whose TOML does not parse — present but unreadable.
fn seed_unparseable_slice(root: &Path, id: u32) {
    write(
        root,
        &format!(".doctrine/slice/{id:03}/slice-{id:03}.toml"),
        "id = [unterminated\n",
    );
}

/// The `[[relation]]` row making a slice supersede `target`.
fn supersedes_row(target: &str) -> String {
    format!("\n[[relation]]\nlabel = \"supersedes\"\ntarget = \"{target}\"\n")
}

/// `compare record <a> <b> <response...>` that must succeed; its output.
fn record(root: &Path, a: &str, b: &str, response: &[&str]) -> Output {
    let mut args = vec!["compare", "record", a, b];
    args.extend_from_slice(response);
    let out = run(root, &args);
    ok(&out);
    out
}

/// The note lines a calibrating write over `ids` prints on stderr.
fn gauge_note(ids: &str) -> String {
    format!(
        "note: valued by the gauge (no human value in their comparison component): {ids}\n\
         \x20 calibrate with: doctrine value set <id> <magnitude> --rater human\n"
    )
}

/// The members line of a stderr that opens with the incomplete lead: the
/// text after the lead's own line.
fn after_incomplete_lead<'a>(err: &'a str, lead: &str) -> &'a str {
    err.strip_prefix(lead)
        .unwrap_or_else(|| panic!("stderr must open with the incomplete line `{lead}`:\n{err}"))
}

/// C-25 + stream order: the write's normal line is on STDOUT with no note; the
/// note and its `--rater human` hint are on STDERR, naming the exact ids — the
/// earlier-row member SL-003 included.
#[test]
fn gauge_note_goes_to_stderr_after_the_stdout_line() {
    let dir = project();
    let root = dir.path();
    for id in 1..=3 {
        seed_live_slice(root, id, "");
    }
    record(root, "SL-002", "SL-003", &["--prefer", "a"]);

    let out = record(root, "SL-001", "SL-002", &["--equal"]);

    let so = stdout(&out);
    assert!(so.starts_with("compare: captured "), "{so}");
    assert!(!so.contains("note:"), "no note on stdout: {so}");
    assert_eq!(
        stderr(&out),
        gauge_note("SL-001, SL-002, SL-003"),
        "stderr is exactly the note and the hint"
    );
}

/// Corpus for the F-4 probe and its control (RV-434): P=SL-001, M=SL-002,
/// Q=SL-003, superseder X=SL-004. Two anchor-free equal-effort rows P>M and
/// M>Q are recorded; the measured write is `P = Q`.
///
/// Readable, X's `supersedes` edge marks M superseded, so M's rows are inert and
/// the component of the write is {P, Q}. If X cannot be read that fact is
/// missing: M's rows stay active and the component is {P, M, Q}.
fn seed_superseder_corpus(root: &Path, superseder_extra: Option<&str>) {
    seed_live_slice(root, 1, "");
    seed_live_slice(root, 2, "");
    seed_live_slice(root, 3, "");
    match superseder_extra {
        Some(extra) => seed_live_slice(root, 4, extra),
        None => seed_unparseable_slice(root, 4),
    }
    record(root, "SL-001", "SL-002", &["--prefer", "a"]);
    record(root, "SL-002", "SL-003", &["--prefer", "a"]);
}

/// RV-434 F-4 (C-33/C-37): a present-but-unparseable entity whose missing
/// `supersedes` edge on a member changes the answer. The valid write succeeds,
/// stderr leads with the incomplete line naming the entity, and the member set
/// that follows is not presented as clean.
#[test]
fn record_with_unparseable_superseder_reports_incomplete() {
    let dir = project();
    let root = dir.path();
    seed_superseder_corpus(root, None);

    let out = run(root, &["compare", "record", "SL-001", "SL-003", "--equal"]);

    assert!(
        out.status.success(),
        "the write still succeeds: {}",
        stderr(&out)
    );
    let err = stderr(&out);
    let rest = after_incomplete_lead(
        &err,
        "gauge check incomplete: 1 entities unreadable (SL-004)\n",
    );
    assert_eq!(
        rest,
        gauge_note("SL-001, SL-002, SL-003"),
        "M (SL-002) is wrongly live without the superseder, so it is named — under the incomplete lead"
    );
}

/// The control for the F-4 probe: the SAME write with the superseder readable.
/// No incomplete line; M is superseded, its rows are inert, and the
/// independently stated set is {P, Q} — different from the probe's.
#[test]
fn readable_superseder_control() {
    let dir = project();
    let root = dir.path();
    seed_superseder_corpus(root, Some(&supersedes_row("SL-002")));

    let out = run(root, &["compare", "record", "SL-001", "SL-003", "--equal"]);

    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        stderr(&out),
        gauge_note("SL-001, SL-003"),
        "no incomplete line; the superseded M is not named"
    );
}

/// C-31 empty form: a degraded scan with no gauge member never prints nothing.
/// Human anchors cover both components, so the readable answer is empty — the
/// incomplete lead and `none found among readable entities` say so.
#[test]
fn degraded_scan_with_no_gauge_member_says_none_found() {
    let dir = project();
    let root = dir.path();
    seed_live_slice(root, 1, "");
    seed_live_slice(root, 2, "");
    seed_unparseable_slice(root, 9);
    ok(&run(
        root,
        &["value", "set", "SL-001", "9", "--rater", "human"],
    ));
    ok(&run(
        root,
        &["value", "set", "SL-002", "3", "--rater", "human"],
    ));

    let out = record(root, "SL-001", "SL-002", &["--prefer", "a"]);

    assert_eq!(
        stderr(&out),
        "gauge check incomplete: 1 entities unreadable (SL-009)\n\
         note: valued by the gauge: none found among readable entities\n"
    );
}

/// RV-437 F-3: an estimate-frame write touches no VALUE row, so the gauge has no
/// member — but the read is degraded (SL-009 unreadable), so C-31's empty form
/// still speaks: the incomplete lead plus `none found among readable entities`.
#[test]
fn estimate_write_with_degraded_scan_reports_incomplete() {
    let dir = project();
    let root = dir.path();
    seed_live_slice(root, 1, "");
    seed_live_slice(root, 2, "");
    seed_unparseable_slice(root, 9);

    let out = run(
        root,
        &[
            "compare",
            "record",
            "SL-001",
            "SL-002",
            "--frame",
            "more-work",
            "--prefer",
            "a",
        ],
    );

    ok(&out);
    assert_eq!(
        stderr(&out),
        "gauge check incomplete: 1 entities unreadable (SL-009)\n\
         note: valued by the gauge: none found among readable entities\n",
        "a no-touch write beside a degraded scan still discloses"
    );
}

/// The control for that probe: the SAME no-touch write over a clean read stays
/// silent — zero touched subjects and nothing unreadable prints nothing.
#[test]
fn estimate_write_with_clean_scan_is_silent() {
    let dir = project();
    let root = dir.path();
    seed_live_slice(root, 1, "");
    seed_live_slice(root, 2, "");

    let out = run(
        root,
        &[
            "compare",
            "record",
            "SL-001",
            "SL-002",
            "--frame",
            "more-work",
            "--prefer",
            "a",
        ],
    );

    ok(&out);
    assert_eq!(
        stderr(&out),
        "",
        "a clean read with no touched value row is silent"
    );
}

/// SL-001 holds the component's only human value; SL-001 > SL-002 > SL-003 are
/// recorded as value-domain order rows (the `compare record` default frame).
fn seed_calibrated_component(root: &Path) {
    for id in 1..=3 {
        seed_live_slice(root, id, "");
    }
    ok(&run(
        root,
        &["value", "set", "SL-001", "9", "--rater", "human"],
    ));
    record(root, "SL-001", "SL-002", &["--prefer", "a"]);
    record(root, "SL-002", "SL-003", &["--prefer", "a"]);
}

/// C-25 + stream order on `value clear`: the normal line is on STDOUT with no
/// note; clearing the last human value leaves the whole component — SL-001,
/// SL-002, SL-003 — on the gauge, named on STDERR with the `--rater human` hint.
#[test]
fn value_clear_note_on_stderr_after_stdout() {
    let dir = project();
    let root = dir.path();
    seed_calibrated_component(root);

    let out = run(root, &["value", "clear", "SL-001"]);

    ok(&out);
    let so = stdout(&out);
    assert!(
        so.starts_with("value cleared: SL-001 (1 row(s)) — session "),
        "{so}"
    );
    assert!(!so.contains("note:"), "no note on stdout: {so}");
    assert_eq!(
        stderr(&out),
        gauge_note("SL-001, SL-002, SL-003"),
        "stderr is exactly the note and the hint"
    );
}

/// C-31 on the value path: an unreadable entity leads stderr with the
/// incomplete line; the write still succeeds and the member set follows it.
#[test]
fn value_path_reports_incomplete() {
    let dir = project();
    let root = dir.path();
    seed_calibrated_component(root);
    seed_unparseable_slice(root, 9);

    let out = run(root, &["value", "clear", "SL-001"]);

    ok(&out);
    let err = stderr(&out);
    let rest = after_incomplete_lead(
        &err,
        "gauge check incomplete: 1 entities unreadable (SL-009)\n",
    );
    assert_eq!(rest, gauge_note("SL-001, SL-002, SL-003"));
}
