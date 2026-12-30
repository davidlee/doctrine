// SPDX-License-Identifier: GPL-3.0-only
//! SL-048 PHASE-05 — `link`/`unlink` + forward & corpus validation as BLACK-BOX
//! goldens over the built binary (design §5.4/§5.5).
//!
//! Covers the plan's end-to-end acceptance (EX-1 / VT-5 / VT-6) plus the forward
//! kind-check refusal (VT-2) and the report-only corpus validate (VT-3/VT-4):
//! - `link SL-048 governed_by ADR-010` validates, persists ONE `[[relation]]` row,
//!   is surfaced by `slice show`, and appears in ADR-010's DERIVED inbound as
//!   "governs" via `inspect` (EX-1 / VT-5).
//! - `unlink` round-trips; a second `unlink` is an idempotent no-op (Absent); a
//!   second `link` of the same triple is idempotent (Noop) (VT-6).
//! - `link` refuses an illegal target KIND (`governed_by SL-003`, a slice not
//!   ADR·POL·STD) and a dangling target; a non-`Writable` label names its owning
//!   verb (VT-2 / EX-2).
//! - `validate` reports a `[[relation]]` dangler and is report-only — never rewrites.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::tests_outside_test_module,
    reason = "integration test: fail-fast unwrap/expect are idiomatic, and test fns live at crate root by construction"
)]

use std::fs;
use std::path::Path;
use std::process::Output;

mod common;

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

/// Run the binary against the temp corpus. DOCTRINE_WORKER is explicitly UNSET — the
/// self-arm guard refuses authored writes (`link`/`unlink`) under it, and a stray
/// inherited var would spuriously red the round-trip (mem.pattern.dispatch.
/// worker-verify-unset-doctrine-worker).
fn run(root: &Path, args: &[&str]) -> Output {
    common::doctrine_cmd(root)
        .args(args)
        .arg("-p")
        .arg(root)
        .output()
        .expect("spawn doctrine")
}

fn stdout(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).expect("utf8 stdout")
}
fn stderr(out: &Output) -> String {
    String::from_utf8(out.stderr.clone()).expect("utf8 stderr")
}

/// Seed a minimal slice (no relations) — the migrated shape carries no
/// `[relationships]` table (slice dropped it entirely, OD-3 / PHASE-04).
fn seed_slice(root: &Path, id: u32) {
    let dir = root.join(format!(".doctrine/slice/{id:03}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join(format!("slice-{id:03}.toml")),
        format!(
            "id = {id}\nslug = \"s\"\ntitle = \"fixture\"\nstatus = \"proposed\"\n\
             created = \"2026-01-01\"\nupdated = \"2026-01-01\"\n"
        ),
    )
    .unwrap();
    fs::write(
        dir.join(format!("slice-{id:03}.md")),
        "# fixture\n\nbody.\n",
    )
    .unwrap();
}

/// Seed a minimal ADR — a valid `governed_by` target kind.
fn seed_adr(root: &Path, id: u32) {
    let dir = root.join(format!(".doctrine/adr/{id:03}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join(format!("adr-{id:03}.toml")),
        format!(
            "id = {id}\nslug = \"a\"\ntitle = \"fixture adr\"\nstatus = \"accepted\"\n\
             created = \"2026-01-01\"\nupdated = \"2026-01-01\"\n"
        ),
    )
    .unwrap();
    fs::write(dir.join(format!("adr-{id:03}.md")), "# adr\n\nbody.\n").unwrap();
}

fn slice_toml(root: &Path, id: u32) -> String {
    fs::read_to_string(root.join(format!(".doctrine/slice/{id:03}/slice-{id:03}.toml"))).unwrap()
}

// --- EX-1 / VT-5: link persists + surfaces in show + derived inbound -------

#[test]
fn link_persists_shows_and_appears_in_derived_inbound() {
    let t = tmp();
    let root = t.path();
    seed_slice(root, 48);
    seed_adr(root, 10);

    // link SL-048 governed_by ADR-010
    let out = run(root, &["link", "SL-048", "governed_by", "ADR-010"]);
    assert!(out.status.success(), "link must succeed: {}", stderr(&out));
    assert!(
        stdout(&out).contains("linked"),
        "reports linked: {}",
        stdout(&out)
    );

    // (a) persisted as ONE [[relation]] row with both cells.
    let toml = slice_toml(root, 48);
    assert!(
        toml.contains("[[relation]]"),
        "wrote a relation array: {toml}"
    );
    assert!(toml.contains("label = \"governed_by\""), "{toml}");
    assert!(toml.contains("target = \"ADR-010\""), "{toml}");
    assert_eq!(
        toml.matches("[[relation]]").count(),
        1,
        "exactly one row: {toml}"
    );

    // (b) surfaced by `slice show` on the source.
    let show = run(root, &["slice", "show", "48"]);
    assert!(show.status.success(), "slice show: {}", stderr(&show));
    let st = stdout(&show);
    assert!(
        st.contains("governed_by") && st.contains("ADR-010"),
        "slice show surfaces the new edge: {st}"
    );

    // (c) appears in ADR-010's DERIVED inbound as "governs" (the inbound_name, X5).
    let inspect = run(root, &["inspect", "ADR-010"]);
    assert!(inspect.status.success(), "inspect: {}", stderr(&inspect));
    let it = stdout(&inspect);
    assert!(
        it.contains("governs") && it.contains("SL-048"),
        "ADR-010 derived inbound renders 'governs SL-048': {it}"
    );
}

// --- VT-6: unlink round-trip + double-unlink/double-link idempotency ------

#[test]
fn unlink_round_trips_and_both_directions_are_idempotent() {
    let t = tmp();
    let root = t.path();
    seed_slice(root, 48);
    seed_adr(root, 10);

    // A second identical link is a Noop (idempotent) — file gains no second row.
    assert!(
        run(root, &["link", "SL-048", "governed_by", "ADR-010"])
            .status
            .success()
    );
    let noop = run(root, &["link", "SL-048", "governed_by", "ADR-010"]);
    assert!(noop.status.success());
    assert!(
        stdout(&noop).contains("already linked"),
        "{}",
        stdout(&noop)
    );
    assert_eq!(
        slice_toml(root, 48).matches("[[relation]]").count(),
        1,
        "a re-link never adds a duplicate row"
    );

    // unlink removes the edge from storage, show, and the derived inbound.
    let un = run(root, &["unlink", "SL-048", "governed_by", "ADR-010"]);
    assert!(un.status.success(), "unlink: {}", stderr(&un));
    assert!(stdout(&un).contains("unlinked"), "{}", stdout(&un));
    assert!(
        !slice_toml(root, 48).contains("governed_by"),
        "the edge is gone from storage"
    );
    let inspect = run(root, &["inspect", "ADR-010"]);
    assert!(
        !stdout(&inspect).contains("SL-048"),
        "ADR-010 no longer shows the inbound: {}",
        stdout(&inspect)
    );

    // A second unlink is an idempotent no-op (Absent).
    let again = run(root, &["unlink", "SL-048", "governed_by", "ADR-010"]);
    assert!(
        again.status.success(),
        "double-unlink succeeds: {}",
        stderr(&again)
    );
    assert!(stdout(&again).contains("not linked"), "{}", stdout(&again));
}

// --- VT-2 / EX-2: forward & policy refusals -------------------------------

#[test]
fn link_refuses_illegal_target_kind_dangler_and_lifecycle_label() {
    let t = tmp();
    let root = t.path();
    seed_slice(root, 48);
    seed_slice(root, 3);
    seed_adr(root, 10);

    // (a) legal-KIND refusal: governed_by → ADR·POL·STD, so a slice target is refused
    // even though SL-003 RESOLVES (ensure_ref_resolves passes; the new kind assertion
    // catches it).
    let bad_kind = run(root, &["link", "SL-048", "governed_by", "SL-003"]);
    assert!(!bad_kind.status.success(), "illegal target kind must fail");
    assert!(
        stderr(&bad_kind).contains("ADR") || stderr(&bad_kind).contains("target must"),
        "names the legal target kinds: {}",
        stderr(&bad_kind)
    );
    assert!(
        !slice_toml(root, 48).contains("[[relation]]"),
        "a refused link writes nothing"
    );

    // (b) dangling target: governed_by → ADR-999 (no entity) is refused.
    let dangle = run(root, &["link", "SL-048", "governed_by", "ADR-999"]);
    assert!(!dangle.status.success(), "dangling target must fail");
    assert!(
        stderr(&dangle).contains("does not resolve"),
        "names the dangler: {}",
        stderr(&dangle)
    );

    // (c) LifecycleOnly label (governance supersedes) names its owning verb, never
    // plain link.
    let lifecycle = run(root, &["link", "ADR-010", "supersedes", "ADR-010"]);
    assert!(
        !lifecycle.status.success(),
        "supersedes is not link-writable"
    );
    assert!(
        stderr(&lifecycle).contains("`doctrine supersede`"),
        "names the owning verb: {}",
        stderr(&lifecycle)
    );
}

// --- VT-3: validate reports a [[relation]] dangler, report-only -----------

#[test]
fn validate_reports_relation_dangler_without_rewriting() {
    let t = tmp();
    let root = t.path();
    seed_slice(root, 48);
    seed_adr(root, 10);
    // Link, then DELETE the target out from under the edge to create a dangler.
    assert!(
        run(root, &["link", "SL-048", "governed_by", "ADR-010"])
            .status
            .success()
    );
    fs::remove_dir_all(root.join(".doctrine/adr/010")).unwrap();

    let before = slice_toml(root, 48);
    let val = run(root, &["validate"]);
    assert!(!val.status.success(), "a dangler forces a non-zero exit");
    let report = stdout(&val);
    assert!(
        report.contains("SL-048") && report.contains("ADR-010") && report.contains("dangling"),
        "validate reports the dangling edge: {report}"
    );
    // Report-only: the source TOML is byte-unchanged.
    assert_eq!(
        before,
        slice_toml(root, 48),
        "validate never rewrites the corpus"
    );
}

// --- ISS-553: one edge has one spelling -----------------------------------

const MEM_UID: &str = "mem_018f3a1b2c3d4e5f60718293a4b5c6d7";

fn memory_path(root: &Path) -> std::path::PathBuf {
    root.join(format!(".doctrine/memory/items/{MEM_UID}/memory.toml"))
}

fn seed_memory(root: &Path) {
    let path = memory_path(root);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        format!("uid = \"{MEM_UID}\"\ncreated = \"2026-01-01\"\nupdated = \"2026-01-01\"\n"),
    )
    .unwrap();
}

fn seed_issue(root: &Path, id: u32) {
    let dir = root.join(format!(".doctrine/backlog/issue/{id:03}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join(format!("backlog-{id:03}.toml")),
        format!(
            "id = {id}\nslug = \"i\"\ntitle = \"fixture\"\nkind = \"issue\"\nstatus = \"open\"\n"
        ),
    )
    .unwrap();
}

/// Append a row as an older binary stored it: the target exactly as typed.
fn store_row(path: &Path, label: &str, target: &str) {
    let mut text = fs::read_to_string(path).unwrap();
    text.push_str(&format!(
        "\n[[relation]]\nlabel = \"{label}\"\ntarget = \"{target}\"\n"
    ));
    fs::write(path, text).unwrap();
}

fn slice_path(root: &Path, id: u32) -> std::path::PathBuf {
    root.join(format!(".doctrine/slice/{id:03}/slice-{id:03}.toml"))
}

/// The stored relation targets, in file order.
fn targets(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|l| l.strip_prefix("target = \"")?.strip_suffix('"'))
        .map(str::to_owned)
        .collect()
}

/// Run a verb that must succeed; return its trimmed stdout.
fn ok(root: &Path, args: &[&str]) -> String {
    let out = run(root, args);
    assert!(out.status.success(), "{args:?}: {}", stderr(&out));
    stdout(&out).trim().to_owned()
}

#[test]
fn link_stores_and_prints_the_canonical_id_for_every_spelling() {
    for typed in ["SL-4", "SL-04", "4", "SL-004"] {
        let t = tmp();
        let root = t.path();
        seed_slice(root, 1);
        seed_slice(root, 4);
        assert_eq!(
            ok(root, &["link", "SL-1", "related", typed]),
            "linked: SL-001 related SL-004"
        );
        assert_eq!(
            ok(root, &["link", "SL-001", "related", "SL-004"]),
            "already linked: SL-001 related SL-004"
        );
        assert_eq!(targets(&slice_path(root, 1)), ["SL-004"], "typed {typed}");
    }
}

#[test]
fn link_recognises_a_stored_short_form_row() {
    for stored in ["SL-4", "4"] {
        let t = tmp();
        let root = t.path();
        seed_slice(root, 1);
        seed_slice(root, 4);
        store_row(&slice_path(root, 1), "related", stored);
        assert_eq!(
            ok(root, &["link", "SL-001", "related", "SL-004"]),
            "already linked: SL-001 related SL-004"
        );
        assert_eq!(targets(&slice_path(root, 1)), [stored]);
    }
}

#[test]
fn unlink_removes_every_spelling_of_the_edge_and_no_other() {
    for typed in ["SL-4", "4", "SL-004"] {
        let t = tmp();
        let root = t.path();
        seed_slice(root, 1);
        seed_slice(root, 4);
        for stored in ["4", "SL-4", "SL-40", "SL-004"] {
            store_row(&slice_path(root, 1), "related", stored);
        }
        assert_eq!(
            ok(root, &["unlink", "SL-1", "related", typed]),
            "unlinked: SL-001 related SL-004"
        );
        assert_eq!(targets(&slice_path(root, 1)), ["SL-40"], "typed {typed}");
        assert_eq!(
            ok(root, &["unlink", "SL-1", "related", typed]),
            "not linked: SL-001 related SL-004"
        );
    }
}

/// The target entity is gone: prefixed forms still match each other, and a bare
/// number, which now names nothing, still matches itself.
#[test]
fn unlink_clears_a_target_that_no_longer_resolves() {
    for (stored, typed) in [("SL-4", "SL-004"), ("SL-004", "SL-4"), ("4", "4")] {
        let t = tmp();
        let root = t.path();
        seed_slice(root, 1);
        store_row(&slice_path(root, 1), "related", stored);
        let out = ok(root, &["unlink", "SL-001", "related", typed]);
        assert!(out.starts_with("unlinked"), "{stored} / {typed}: {out}");
        assert!(targets(&slice_path(root, 1)).is_empty());
    }
}

/// `drift` targets are free text, even when they look like an id.
#[test]
fn free_text_targets_are_stored_and_matched_as_typed() {
    let t = tmp();
    let root = t.path();
    seed_issue(root, 1);
    seed_slice(root, 4);
    let path = root.join(".doctrine/backlog/issue/001/backlog-001.toml");
    for typed in ["SL-4", "SL-004"] {
        assert_eq!(
            ok(root, &["link", "ISS-001", "drift", typed]),
            format!("linked: ISS-001 drift {typed}")
        );
    }
    ok(root, &["unlink", "ISS-001", "drift", "SL-004"]);
    assert_eq!(targets(&path), ["SL-4"]);
}

#[test]
fn memory_sources_share_the_canonical_target_rule() {
    let t = tmp();
    let root = t.path();
    seed_memory(root);
    seed_slice(root, 4);
    let path = memory_path(root);

    assert_eq!(
        ok(root, &["link", MEM_UID, "related", "4"]),
        format!("linked: {MEM_UID} related SL-004")
    );
    assert_eq!(
        ok(root, &["link", MEM_UID, "related", "SL-4"]),
        format!("already linked: {MEM_UID} related SL-004")
    );
    ok(root, &["link", MEM_UID, "related", "some free text"]);
    store_row(&path, "related", "SL-4");
    ok(root, &["unlink", MEM_UID, "related", "SL-004"]);
    assert_eq!(targets(&path), ["some free text"]);
}

// --- IMP-508 / ISS-236: a refused link says what would have worked ---------

const PAIR_HEADING: &str = "Legal from";

/// Run a `link` that must be refused; its message.
fn refused(root: &Path, args: &[&str]) -> String {
    let out = run(root, args);
    assert!(!out.status.success(), "{args:?} must be refused");
    stderr(&out)
}

#[test]
fn link_refusal_names_the_edges_legal_between_the_two_kinds() {
    let t = tmp();
    let root = t.path();
    seed_slice(root, 48);
    seed_issue(root, 7);

    for args in [
        // An unknown label, and a real one this source may not author.
        &["link", "ISS-007", "bogus", "SL-048"][..],
        &["link", "ISS-007", "supports", "SL-048"],
        // A label whose target kind is wrong.
        &["link", "ISS-007", "governed_by", "SL-048"],
        // A role that is missing, illegal, or not applicable.
        &["link", "ISS-007", "references", "SL-048"],
        &[
            "link",
            "ISS-007",
            "references",
            "SL-048",
            "--role",
            "implements",
        ],
        &["link", "ISS-007", "related", "SL-048", "--role", "concerns"],
        // A legal edge that another command writes.
        &["link", "ISS-007", "needs", "SL-048"],
        // Short forms name the same pair.
        &["link", "ISS-7", "bogus", "48"],
    ] {
        let message = refused(root, args);
        let (_, pair) = message
            .split_once("Legal from ISS to SL:")
            .unwrap_or_else(|| panic!("{args:?} names the pair: {message}"));
        assert!(pair.contains("references --role concerns"), "{message}");
        assert!(pair.contains("related"), "{message}");
        assert!(pair.contains("(doctrine needs)"), "{message}");
        assert!(!pair.contains("governed_by"), "{message}");
    }
}

#[test]
fn link_refusal_says_when_no_edge_is_legal_for_the_pair() {
    let t = tmp();
    let root = t.path();
    seed_adr(root, 10);
    seed_issue(root, 7);
    let message = refused(root, &["link", "ADR-010", "related", "ISS-007"]);
    assert!(
        message.contains("No legal edge from ADR to ISS"),
        "{message}"
    );
}

#[test]
fn link_refusal_omits_the_pair_when_the_label_was_not_the_problem() {
    let t = tmp();
    let root = t.path();
    seed_slice(root, 48);
    seed_slice(root, 3);
    for args in [
        &["link", "SL-048", "related", "SL-003", "--degree", "partial"][..],
        &["link", "SL-048", "related", "SL-999"],
        &["link", "SL-048", "bogus", "not a ref"],
    ] {
        let message = refused(root, args);
        assert!(!message.contains(PAIR_HEADING), "{args:?}: {message}");
        assert!(!message.contains("No legal edge"), "{args:?}: {message}");
    }
}

#[test]
fn refusals_list_each_label_once_with_its_roles() {
    let t = tmp();
    let root = t.path();
    seed_slice(root, 48);
    for verb in ["link", "unlink"] {
        let message = refused(root, &[verb, "SL-048", "bogus", "SL-999"]);
        assert_eq!(message.matches("references").count(), 1, "{message}");
        assert!(
            message.contains("references (--role implements|originates_from|concerns)"),
            "{message}"
        );
    }
}
