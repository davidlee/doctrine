#!/usr/bin/env python3
"""Tests for obs_ledger.py (IMP-528). Run: python3 scripts/test_obs_ledger.py"""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

import obs_ledger as L  # noqa: E402

FRICTION = '''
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
'''

SUPERSESSION = '''
schema = "doctrine.observation"
schema_version = 1
uid = "s1"
recorded_at = "2026-09-28T00:00:00Z"
kind = "supersession"
old_uid = "u1"
replacement_uid = "u2"
reason = "inverted"
'''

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
    done = [{
      "uid": "u1", "content_hash": r1["content_hash"],
      "versions": {"surface": 1, "tags": 1, "restatement": 1},
      "facets": {"surface": "graph", "tags": [], "restatement": "x"},
    }]
    self.assertEqual(L.pending([r1, r2], done, SCHEMA), {
      "u1": ["conditions"], "u2": ["conditions", "restatement", "surface", "tags"]})

  def test_bumped_facet_version_is_pending_alone(self):
    r1 = friction("u1")
    done = [{
      "uid": "u1", "content_hash": r1["content_hash"],
      "versions": {"surface": 1, "tags": 1, "restatement": 1, "conditions": 1}, "facets": {},
    }]
    schema = {"facets": dict(SCHEMA["facets"], surface={"version": 2, "type": "enum", "values": ["graph"]})}
    self.assertEqual(L.pending([r1], done, schema), {"u1": ["surface"]})

  def test_superseded_records_are_not_pending(self):
    r1 = friction("u1")
    r1["superseded_by"] = "u2"
    self.assertEqual(L.pending([r1], [], SCHEMA), {})


class CurrentTest(unittest.TestCase):
  def test_latest_row_wins_per_facet(self):
    rows = [
      {"uid": "u1", "content_hash": "h", "versions": {"surface": 1, "tags": 1},
       "facets": {"surface": "graph", "tags": ["a"]}},
      {"uid": "u1", "content_hash": "h", "versions": {"surface": 2},
       "facets": {"surface": "dispatch"}},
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


if __name__ == "__main__":
  unittest.main()
