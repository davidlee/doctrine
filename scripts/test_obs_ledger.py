#!/usr/bin/env python3
"""Tests for obs_ledger.py (IMP-528). Run: python3 scripts/test_obs_ledger.py"""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

import obs_ledger as L

FRICTION = """
schema = "doctrine.observation"
schema_version = 1
uid = "u1"
recorded_at = "2026-09-27T12:16:41Z"
kind = "friction"
summary = "link refused SL-123 specs SPEC-004"
detail = "used references --role implements; see ISS-465 and ISS-465"

[facets.execution]
schema_version = 1
command = "observation record"
command_origin = "automatic"

[facets.work_context]
schema_version = 1
slice = "SL-233"
slice_origin = "explicit"
"""

SUPERSESSION = """
schema = "doctrine.observation"
schema_version = 1
uid = "s1"
recorded_at = "2026-09-28T00:00:00Z"
kind = "supersession"
old_uid = "u1"
replacement_uid = "u2"
reason = "inverted"
"""

SCHEMA = {
  "facets": {
    "surface": {"version": 1, "type": "enum", "values": ["graph", "dispatch"]},
    "tags": {"version": 1, "type": "list"},
    "restatement": {"version": 1, "type": "text"},
    "conditions": {"version": 1, "type": "keyed", "keys": ["skill", "lang"]},
  }
}


def friction(uid: str, repo: str = "r", summary: str = "s", detail: str = "") -> dict:
  return L.normalise(
    {"uid": uid, "kind": "friction", "recorded_at": "t", "summary": summary, "detail": detail},
    repo,
  )


class ParseTest(unittest.TestCase):
  def test_friction_record_normalises_with_refs_and_context(self):
    rec = L.parse_record(FRICTION, "doctrine")
    self.assertEqual(rec["uid"], "u1")
    self.assertEqual(rec["repo"], "doctrine")
    self.assertEqual(rec["refs"], ["ISS-465", "SL-123", "SPEC-004"])
    self.assertEqual(rec["slice"], "SL-233")
    self.assertEqual(rec["command"], "observation record")
    self.assertEqual(len(rec["content_hash"]), 16)

  def test_content_hash_tracks_text_only(self):
    a = friction("a", summary="x", detail="y")
    b = friction("b", repo="other", summary="x", detail="y")
    c = friction("c", summary="x", detail="z")
    self.assertEqual(a["content_hash"], b["content_hash"])
    self.assertNotEqual(a["content_hash"], c["content_hash"])


class ResolveTest(unittest.TestCase):
  def test_dedupes_by_uid_keeping_all_repos(self):
    recs = L.resolve([friction("u1", "nemesis"), friction("u1", "nemesis-alt")], [])
    self.assertEqual(len(recs), 1)
    self.assertEqual(recs[0]["repos"], ["nemesis", "nemesis-alt"])

  def test_supersession_marks_old_record(self):
    controls = [L.parse_record(SUPERSESSION, "doctrine")]
    recs = L.resolve([friction("u1"), friction("u2")], controls)
    by = {r["uid"]: r for r in recs}
    self.assertEqual(by["u1"]["superseded_by"], "u2")
    self.assertIsNone(by["u2"]["superseded_by"])


class ValidateTest(unittest.TestCase):
  def test_accepts_known_values(self):
    row = {"uid": "u1", "content_hash": "h", "facets": {"surface": "graph", "tags": ["a"]}}
    self.assertEqual(L.validate(row, SCHEMA), [])

  def test_rejects_unknown_enum_value_and_unknown_facet(self):
    row = {"uid": "u1", "content_hash": "h", "facets": {"surface": "nope", "colour": "red"}}
    errors = L.validate(row, SCHEMA)
    self.assertEqual(len(errors), 2)

  def test_keyed_values_need_a_known_namespace_and_a_kebab_value(self):
    ok = {"uid": "u1", "content_hash": "h", "facets": {"conditions": ["skill:execute", "lang:go"]}}
    self.assertEqual(L.validate(ok, SCHEMA), [])
    bad = {"uid": "u1", "content_hash": "h", "facets": {"conditions": ["mood:grumpy", "lang:Go Lang", "go"]}}
    self.assertEqual(len(L.validate(bad, SCHEMA)), 1)
    self.assertIn("mood:grumpy", L.validate(bad, SCHEMA)[0])

  def test_rejects_missing_identity(self):
    self.assertTrue(L.validate({"facets": {}}, SCHEMA))


class PendingTest(unittest.TestCase):
  def test_pending_is_per_facet_version_and_content(self):
    r1, r2 = friction("u1", summary="a"), friction("u2", summary="b")
    done = [
      {
        "uid": "u1",
        "content_hash": r1["content_hash"],
        "versions": {"surface": 1, "tags": 1, "restatement": 1},
        "facets": {"surface": "graph", "tags": [], "restatement": "x"},
      }
    ]
    self.assertEqual(
      L.pending([r1, r2], done, SCHEMA),
      {"u1": ["conditions"], "u2": ["conditions", "restatement", "surface", "tags"]},
    )

  def test_bumped_facet_version_is_pending_alone(self):
    r1 = friction("u1")
    done = [
      {
        "uid": "u1",
        "content_hash": r1["content_hash"],
        "versions": {"surface": 1, "tags": 1, "restatement": 1, "conditions": 1},
        "facets": {},
      }
    ]
    schema = {"facets": dict(SCHEMA["facets"], surface={"version": 2, "type": "enum", "values": ["graph"]})}
    self.assertEqual(L.pending([r1], done, schema), {"u1": ["surface"]})

  def test_superseded_records_are_not_pending(self):
    r1 = friction("u1")
    r1["superseded_by"] = "u2"
    self.assertEqual(L.pending([r1], [], SCHEMA), {})


class CurrentTest(unittest.TestCase):
  def test_latest_row_wins_per_facet(self):
    rows = [
      {
        "uid": "u1",
        "content_hash": "h",
        "versions": {"surface": 1, "tags": 1},
        "facets": {"surface": "graph", "tags": ["a"]},
      },
      {"uid": "u1", "content_hash": "h", "versions": {"surface": 2}, "facets": {"surface": "dispatch"}},
    ]
    self.assertEqual(L.current(rows)["u1"], {"surface": "dispatch", "tags": ["a"]})


class ParseLinesTest(unittest.TestCase):
  def test_bad_json_line_is_reported_not_fatal(self):
    rows, errors = L.parse_lines('{"uid": "a"}\n{"uid": "b" "x"}\n\n{"uid": "c"}\n')
    self.assertEqual([r["uid"] for r in rows], ["a", "c"])
    self.assertEqual(len(errors), 1)
    self.assertIn("line 2", errors[0])


class KnownValuesTest(unittest.TestCase):
  def test_counts_current_values_for_text_and_list_facets(self):
    rows = [
      {"uid": "u1", "facets": {"recurrence_key": "a", "conditions": ["skill:execute"]}},
      {"uid": "u2", "facets": {"recurrence_key": "a", "conditions": ["skill:execute", "lang:go"]}},
      {"uid": "u2", "facets": {"recurrence_key": "b"}},
    ]
    self.assertEqual(L.known_values(rows, "recurrence_key"), {"a": 1, "b": 1})
    self.assertEqual(L.known_values(rows, "conditions"), {"lang:go": 1, "skill:execute": 2})


class SampleTest(unittest.TestCase):
  def test_stratified_sample_covers_every_repo_and_is_stable(self):
    recs = [friction(f"d{i}", "doctrine") for i in range(50)] + [friction("o1", "oubliette")]
    a = L.sample(recs, 10, seed=1)
    self.assertEqual(len(a), 10)
    self.assertIn("o1", [r["uid"] for r in a])
    self.assertEqual(a, L.sample(recs, 10, seed=1))


THEMES = {
  "theme": [
    {
      "id": "retrieve-query",
      "title": "retrieve query shape",
      "surface": "memory",
      "keys": ["a", "b"],
      "status": "open",
      "links": [],
      "note": "",
    },
    {
      "id": "gate-noise",
      "title": "gate output noise",
      "surface": "verification",
      "keys": ["c"],
      "status": "fixed",
      "links": ["SL-120"],
      "fixed_in": "SL-120",
      "status_checked": "2026-12-03",
    },
  ],
  "loose": {"keys": ["d"]},
}
SURFACES = ["memory", "verification"]


def themes(**overrides) -> dict:
  """THEMES with the first theme's fields overridden."""
  first = dict(THEMES["theme"][0], **overrides)
  return dict(THEMES, theme=[first, *THEMES["theme"][1:]])


class ValidateThemesTest(unittest.TestCase):
  def test_accepts_well_formed_themes(self):
    self.assertEqual(L.validate_themes(THEMES, SURFACES), [])

  def test_rejects_bad_identity_surface_and_status(self):
    errors = L.validate_themes(themes(id="Not Kebab", surface="nope", status="done"), SURFACES)
    self.assertEqual(len(errors), 3)

  def test_a_key_belongs_to_one_place(self):
    errors = L.validate_themes(themes(keys=["a", "c"]), SURFACES)
    self.assertEqual(len(errors), 1)
    self.assertIn("'c'", errors[0])
    loose = dict(THEMES, loose={"keys": ["a"]})
    self.assertEqual(len(L.validate_themes(loose, SURFACES)), 1)

  def test_duplicate_ids_and_empty_keys_are_rejected(self):
    dup = dict(THEMES, theme=[THEMES["theme"][0], dict(THEMES["theme"][0], keys=["x"])])
    self.assertTrue(any("duplicate" in e for e in L.validate_themes(dup, SURFACES)))
    self.assertTrue(L.validate_themes(themes(keys=[]), SURFACES))

  def test_links_must_be_entity_ids(self):
    self.assertTrue(L.validate_themes(themes(links=["see slice 12"]), SURFACES))

  def test_status_needs_its_evidence(self):
    # tracked → a link; fixed → fixed_in; tracked or fixed → status_checked
    self.assertEqual(len(L.validate_themes(themes(status="tracked"), SURFACES)), 2)
    fixed = themes(status="fixed", links=["SL-001"], status_checked="2026-12-03")
    self.assertEqual(len(L.validate_themes(fixed, SURFACES)), 1)


class ThemePendingTest(unittest.TestCase):
  def test_keys_neither_themed_nor_loose_are_pending(self):
    known = {"a": 3, "c": 1, "d": 1, "e": 2, "f": 1}
    self.assertEqual(L.theme_pending(known, THEMES), ["e", "f"])

  def test_no_themes_file_means_everything_pending(self):
    self.assertEqual(L.theme_pending({"a": 1}, {}), ["a"])


class KeySummaryTest(unittest.TestCase):
  def test_majority_surface_count_and_one_restatement_per_key(self):
    facets = {
      "u1": {"recurrence_key": "a", "surface": "memory", "restatement": "first"},
      "u2": {"recurrence_key": "a", "surface": "memory", "restatement": "second"},
      "u3": {"recurrence_key": "a", "surface": "graph", "restatement": "third"},
      "u4": {"recurrence_key": "b", "surface": "graph", "restatement": "only"},
      "u5": {"surface": "graph"},
    }
    self.assertEqual(
      L.key_summary(facets),
      {
        "a": {"surface": "memory", "count": 3, "restatement": "first"},
        "b": {"surface": "graph", "count": 1, "restatement": "only"},
      },
    )


class AnnotatorKnownTest(unittest.TestCase):
  def test_sends_theme_catalogue_and_recurring_keys_only(self):
    rows = [
      {"uid": "u1", "facets": {"recurrence_key": "a", "conditions": ["skill:x"]}},
      {"uid": "u2", "facets": {"recurrence_key": "e"}},
      {"uid": "u3", "facets": {"recurrence_key": "e"}},
      {"uid": "u4", "facets": {"recurrence_key": "f"}},
    ]
    known = L.annotator_known(rows, THEMES)
    self.assertEqual(known["recurrence_key"], {"e": 2})
    self.assertEqual(known["conditions"], {"skill:x": 1})
    self.assertEqual(known["themes"]["retrieve-query"], {"title": "retrieve query shape", "keys": ["a", "b"]})


PROPOSAL = {
  "themes": [{"id": "new-one", "title": "a new problem", "keys": ["e"], "note": "why"}],
  "extend": {"retrieve-query": ["f"]},
  "loose": ["g"],
}


class MergeThemesTest(unittest.TestCase):
  def test_new_themes_open_existing_extend_loose_appends(self):
    merged = L.merge_themes(THEMES, PROPOSAL, "memory")
    by = {t["id"]: t for t in merged["theme"]}
    self.assertEqual(
      by["new-one"],
      {
        "id": "new-one",
        "title": "a new problem",
        "surface": "memory",
        "keys": ["e"],
        "status": "open",
        "links": [],
        "note": "why",
      },
    )
    self.assertEqual(by["retrieve-query"]["keys"], ["a", "b", "f"])
    self.assertEqual(merged["loose"]["keys"], ["d", "g"])
    self.assertEqual(THEMES["theme"][0]["keys"], ["a", "b"])  # input untouched

  def test_extending_an_unknown_theme_is_an_error(self):
    with self.assertRaises(ValueError):
      L.merge_themes(THEMES, {"extend": {"nope": ["x"]}}, "memory")


class DumpThemesTest(unittest.TestCase):
  def test_round_trips_through_toml(self):
    import tomllib

    merged = L.merge_themes(THEMES, PROPOSAL, "memory")
    self.assertEqual(tomllib.loads(L.dump_themes(merged)), merged)


class UpdateThemesTest(unittest.TestCase):
  def test_update_overwrites_status_fields_of_existing_themes(self):
    update = {
      "retrieve-query": {
        "status": "tracked",
        "links": ["IMP-001"],
        "status_checked": "2026-12-03",
        "evidence": "IMP-001 is open and names this defect",
      }
    }
    merged = L.merge_themes(THEMES, {"update": update}, "memory")
    first = merged["theme"][0]
    self.assertEqual((first["status"], first["links"], first["keys"]), ("tracked", ["IMP-001"], ["a", "b"]))
    self.assertEqual(L.validate_themes(merged, SURFACES), [])

  def test_update_cannot_touch_identity_or_membership(self):
    with self.assertRaises(ValueError):
      L.merge_themes(THEMES, {"update": {"retrieve-query": {"keys": ["z"]}}}, "memory")
    with self.assertRaises(ValueError):
      L.merge_themes(THEMES, {"update": {"nope": {"status": "open"}}}, "memory")


LINK_STATS = {
  "retrieve-query": {"count": 5, "last_recorded": "2026-11-01T00:00:00Z"},
  "gate-noise": {"count": 4, "last_recorded": "2026-12-02T00:00:00Z"},
}


class LinkPendingTest(unittest.TestCase):
  def test_unchecked_and_recurred_since_check_are_pending(self):
    # retrieve-query never checked; gate-noise checked 2026-12-03, nothing newer
    self.assertEqual(L.link_pending(THEMES, LINK_STATS, min_records=3), ["retrieve-query"])
    newer = dict(LINK_STATS, **{"gate-noise": {"count": 4, "last_recorded": "2026-12-04T09:00:00Z"}})
    self.assertEqual(L.link_pending(THEMES, newer, min_records=3), ["gate-noise", "retrieve-query"])

  def test_small_themes_wait(self):
    self.assertEqual(L.link_pending(THEMES, LINK_STATS, min_records=6), [])


class ThemeStatsTest(unittest.TestCase):
  def test_counts_cost_recency_and_repos_of_active_member_records(self):
    recs = [friction("u1", "r1"), friction("u2", "r2"), friction("u3", "r1")]
    recs[0]["recorded_at"], recs[1]["recorded_at"] = "2026-10-01T00:00:00Z", "2026-11-01T00:00:00Z"
    recs = L.resolve(recs, [])
    next(r for r in recs if r["uid"] == "u3")["superseded_by"] = "u9"
    facets = {
      "u1": {"recurrence_key": "a", "cost": "minor"},
      "u2": {"recurrence_key": "b", "cost": "blocked"},
      "u3": {"recurrence_key": "a", "cost": "blocked"},
    }
    st = L.theme_stats(recs, facets, THEMES)["retrieve-query"]
    self.assertEqual((st["count"], st["cost"], st["repos"]), (2, 5, ["r1", "r2"]))
    self.assertEqual(st["last_recorded"], "2026-11-01T00:00:00Z")


class RankThemesTest(unittest.TestCase):
  def test_score_is_cost_weight_decayed_by_age_and_fixed_themes_drop_out(self):
    stats = {
      "retrieve-query": {"count": 4, "cost": 8, "last_recorded": "2026-12-03T00:00:00Z"},
      "gate-noise": {"count": 9, "cost": 20, "last_recorded": "2026-12-03T00:00:00Z"},
    }
    ranked = L.rank_themes(THEMES, stats, today="2026-12-03")
    self.assertEqual([r["id"] for r in ranked], ["retrieve-query"])  # gate-noise is fixed
    self.assertEqual(ranked[0]["score"], 8.0)
    old = dict(
      stats, **{"retrieve-query": dict(stats["retrieve-query"], last_recorded="2026-09-04T00:00:00Z")}
    )
    self.assertEqual(L.rank_themes(THEMES, old, today="2026-12-03")[0]["score"], 4.0)  # one half-life


if __name__ == "__main__":
  unittest.main()
