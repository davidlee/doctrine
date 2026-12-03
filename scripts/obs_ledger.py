#!/usr/bin/env python3
"""obs_ledger.py — cross-repo observation annotation ledger (IMP-528).

Research tooling, not product surface. Stdlib only.

Layers (see research/observation-ledger/README.md):
  1. ingest   — friction records from every source repo → .cache/records.jsonl
                (derived, gitignored; holds verbatim text)
  2. annotate — model-written facet rows → annotations.jsonl (committed,
                append-only; one row may carry any subset of facets)
  3. themes   — themes.toml (committed, mutable): recurrence keys clustered,
                linked to backlog / slices, with open / tracked / fixed state
  4. query    — .cache/ledger.sqlite, rebuilt on demand

Subcommands:
  ingest                       rebuild the record cache from sources.toml
  sample N [--seed S]          stratified sample of active records (JSONL)
  pending --out DIR [--batch-size B] [--limit N] [--sample N --seed S]
                               write annotation batches (+ known.json: themes, recurring keys)
  merge FILE --annotator NAME  validate a batch's output rows and append them
  db                           build the sqlite query cache
  stats                        counts per repo and annotation coverage
  themes check                 validate themes.toml
  themes pending --out DIR     one brief per surface of keys in no theme and not loose
  themes merge FILE [--surface S]
                               validate a clustering or linking proposal; write themes.toml
  themes link-pending --out DIR [--min N]
                               one brief per surface of themes whose state needs checking
  themes report --out FILE     markdown: unfixed themes ranked, backlog gaps, recurrences

The pure functions (normalise … sample) carry no disk, clock or environment.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
import re
import sqlite3
import subprocess
import sys
from datetime import date, datetime, timezone
from pathlib import Path

import tomllib

LEDGER_DIR = Path(__file__).resolve().parent.parent / "research" / "observation-ledger"
CACHE_DIR = LEDGER_DIR / ".cache"
RECORDS_CACHE = CACHE_DIR / "records.jsonl"
DB_PATH = CACHE_DIR / "ledger.sqlite"
ANNOTATIONS = LEDGER_DIR / "annotations.jsonl"
SCHEMA_PATH = LEDGER_DIR / "schema.toml"
SOURCES_PATH = LEDGER_DIR / "sources.toml"
THEMES_PATH = LEDGER_DIR / "themes.toml"
RECORDS_SUBDIR = Path(".doctrine/observations/records")

FRICTION_KIND = "friction"
SUPERSESSION_KIND = "supersession"
REF_PATTERN = re.compile(r"\b[A-Z]{2,4}-\d{3,4}\b")
HASH_LEN = 16
KEBAB = re.compile(r"[a-z0-9]+(-[a-z0-9]+)*")
SELF_ID = "IMP-528"  # this ledger's own backlog item; never a link candidate
THEME_STATUSES = ("open", "tracked", "fixed")
ENTITY_ID = re.compile(r"[A-Z]{2,4}-\d{3,4}")


# ── pure layer ──────────────────────────────────────────────────────────


def content_hash(summary: str, detail: str) -> str:
  return hashlib.sha256(f"{summary}\0{detail}".encode()).hexdigest()[:HASH_LEN]


def extract_refs(text: str) -> list[str]:
  return sorted(set(REF_PATTERN.findall(text)))


def normalise(raw: dict, repo: str) -> dict:
  """One parsed TOML record → a flat row. Controls keep their own fields."""
  facets = raw.get("facets", {})
  summary, detail = raw.get("summary", ""), raw.get("detail", "")
  return {
    "uid": raw["uid"],
    "repo": repo,
    "kind": raw["kind"],
    "recorded_at": raw.get("recorded_at", ""),
    "summary": summary,
    "detail": detail,
    "content_hash": content_hash(summary, detail),
    "refs": extract_refs(f"{summary}\n{detail}"),
    "command": facets.get("execution", {}).get("command"),
    "slice": facets.get("work_context", {}).get("slice"),
    "old_uid": raw.get("old_uid"),
    "replacement_uid": raw.get("replacement_uid"),
  }


def parse_record(text: str, repo: str) -> dict:
  return normalise(tomllib.loads(text), repo)


def resolve(frictions: list[dict], controls: list[dict]) -> list[dict]:
  """Dedupe by uid (worktrees of one repo share records) and apply supersessions."""
  by_uid: dict[str, dict] = {}
  for rec in frictions:
    seen = by_uid.get(rec["uid"])
    if seen is None:
      by_uid[rec["uid"]] = dict(rec, repos=[rec["repo"]], superseded_by=None)
    elif rec["repo"] not in seen["repos"]:
      seen["repos"] = sorted(seen["repos"] + [rec["repo"]])
  for ctl in controls:
    if ctl["kind"] == SUPERSESSION_KIND and ctl["old_uid"] in by_uid:
      by_uid[ctl["old_uid"]]["superseded_by"] = ctl["replacement_uid"]
  return sorted(by_uid.values(), key=lambda r: (r["recorded_at"], r["uid"]))


def _bad_keyed(value, keys: list[str]) -> list[str]:
  """Entries of a keyed facet that are not `<known key>:<kebab-value>`."""
  if not isinstance(value, list):
    return [repr(value)]
  bad = []
  for entry in value:
    key, _, val = str(entry).partition(":")
    if key not in keys or not KEBAB.fullmatch(val):
      bad.append(str(entry))
  return bad


def validate(row: dict, schema: dict) -> list[str]:
  errors = [f"missing {k}" for k in ("uid", "content_hash") if not row.get(k)]
  specs = schema["facets"]
  for name, value in row.get("facets", {}).items():
    spec = specs.get(name)
    if spec is None:
      errors.append(f"unknown facet {name!r}")
    elif spec["type"] == "enum" and value not in spec["values"]:
      errors.append(f"{name}: {value!r} not in vocabulary")
    elif spec["type"] == "multi" and not (
      isinstance(value, list) and all(v in spec["values"] for v in value)
    ):
      errors.append(f"{name}: {value!r} has values outside vocabulary")
    elif spec["type"] == "keyed" and (bad := _bad_keyed(value, spec["keys"])):
      errors.append(f"{name}: {', '.join(bad)} not namespace:kebab-value with a known namespace")
    elif spec["type"] == "list" and not isinstance(value, list):
      errors.append(f"{name}: expected a list")
    elif spec["type"] == "text" and not isinstance(value, str):
      errors.append(f"{name}: expected text")
  return errors


def _annotated_versions(rows: list[dict]) -> dict[tuple[str, str], dict[str, int]]:
  out: dict[tuple[str, str], dict[str, int]] = {}
  for row in rows:
    seen = out.setdefault((row["uid"], row["content_hash"]), {})
    for facet, version in row.get("versions", {}).items():
      seen[facet] = max(version, seen.get(facet, 0))
  return out


def pending(records: list[dict], rows: list[dict], schema: dict) -> dict[str, list[str]]:
  """uid → facets whose current version is missing for the record's current text."""
  done = _annotated_versions(rows)
  out = {}
  for rec in records:
    if rec.get("superseded_by"):
      continue
    have = done.get((rec["uid"], rec["content_hash"]), {})
    missing = sorted(name for name, spec in schema["facets"].items() if have.get(name, 0) < spec["version"])
    if missing:
      out[rec["uid"]] = missing
  return out


def current(rows: list[dict]) -> dict[str, dict]:
  """uid → facet values, later rows overriding earlier ones facet by facet."""
  out: dict[str, dict] = {}
  for row in rows:
    out.setdefault(row["uid"], {}).update(row.get("facets", {}))
  return out


def parse_lines(text: str) -> tuple[list[dict], list[str]]:
  """JSON lines → rows, plus one error per unparseable line (never fatal)."""
  rows, errors = [], []
  for n, line in enumerate(text.splitlines(), start=1):
    if not line.strip():
      continue
    try:
      rows.append(json.loads(line))
    except json.JSONDecodeError as exc:
      errors.append(f"line {n}: unparseable JSON ({exc.msg})")
  return rows, errors


def known_values(rows: list[dict], facet: str) -> dict[str, int]:
  """Current values of a text or list facet, with record counts — fed to the
  annotator so it reuses existing keys rather than coining synonyms."""
  counts: dict[str, int] = {}
  for values in current(rows).values():
    value = values.get(facet)
    for v in value if isinstance(value, list) else [value] if value else []:
      counts[v] = counts.get(v, 0) + 1
  return dict(sorted(counts.items()))


def _placements(themes: dict) -> list[tuple[str, str]]:
  """(key, place) for every key in a theme or in the loose list."""
  out = [(k, t.get("id", "?")) for t in themes.get("theme", []) for k in t.get("keys", [])]
  return out + [(k, "loose") for k in themes.get("loose", {}).get("keys", [])]


def _theme_errors(theme: dict, surfaces: list[str]) -> list[str]:
  tid, status, links = theme.get("id", ""), theme.get("status"), theme.get("links", [])
  errors = [] if KEBAB.fullmatch(tid) else [f"id {tid!r} is not kebab-case"]
  if theme.get("surface") not in surfaces:
    errors.append(f"{tid}: surface {theme.get('surface')!r} not in vocabulary")
  if status not in THEME_STATUSES:
    errors.append(f"{tid}: status {status!r} not one of {', '.join(THEME_STATUSES)}")
  if not theme.get("keys"):
    errors.append(f"{tid}: no keys")
  errors += [f"{tid}: link {link!r} is not an entity id" for link in links if not ENTITY_ID.fullmatch(link)]
  if status == "tracked" and not links:
    errors.append(f"{tid}: tracked without a link")
  if status == "fixed" and not theme.get("fixed_in"):
    errors.append(f"{tid}: fixed without fixed_in")
  if status in ("tracked", "fixed") and not theme.get("status_checked"):
    errors.append(f"{tid}: {status} without status_checked")
  return errors


def validate_themes(themes: dict, surfaces: list[str]) -> list[str]:
  """Every theme well formed; ids unique; each key in exactly one theme or loose."""
  errors, ids = [], set()
  for theme in themes.get("theme", []):
    if theme.get("id") in ids:
      errors.append(f"duplicate theme id {theme.get('id')!r}")
    ids.add(theme.get("id"))
    errors += _theme_errors(theme, surfaces)
  places: dict[str, list[str]] = {}
  for key, place in _placements(themes):
    places.setdefault(key, []).append(place)
  errors += [f"key {k!r} placed more than once: {', '.join(p)}" for k, p in places.items() if len(p) > 1]
  return errors


def theme_pending(known_keys: dict[str, int], themes: dict) -> list[str]:
  """Recurrence keys in the corpus that are neither in a theme nor marked loose."""
  placed = {k for k, _ in _placements(themes)}
  return sorted(k for k in known_keys if k not in placed)


def key_summary(facets: dict[str, dict]) -> dict[str, dict]:
  """recurrence key → majority surface, record count, first restatement."""
  by_key: dict[str, list[dict]] = {}
  for values in facets.values():
    if values.get("recurrence_key"):
      by_key.setdefault(values["recurrence_key"], []).append(values)
  out = {}
  for key, group in sorted(by_key.items()):
    surfaces = [v.get("surface") for v in group]
    out[key] = {
      "surface": max(surfaces, key=surfaces.count),
      "count": len(group),
      "restatement": group[0].get("restatement", ""),
    }
  return out


def annotator_known(rows: list[dict], themes: dict) -> dict:
  """What the annotator reuses: the theme catalogue, recurring keys, all conditions.
  Single-use keys are left out so the payload grows with distinct problems, not records."""
  return {
    "themes": {t["id"]: {"title": t["title"], "keys": t["keys"]} for t in themes.get("theme", [])},
    "recurrence_key": {k: n for k, n in known_values(rows, "recurrence_key").items() if n > 1},
    "conditions": known_values(rows, "conditions"),
  }


UPDATABLE = ("status", "links", "fixed_in", "status_checked", "evidence", "note")


def merge_themes(themes: dict, proposal: dict, surface: str) -> dict:
  """Apply one proposal: new themes open on `surface`, `extend` adds keys to existing
  themes, `loose` marks keys reviewed and left unthemed, `update` sets state fields."""
  out = {
    "theme": [dict(t, keys=list(t["keys"])) for t in themes.get("theme", [])],
    "loose": {"keys": list(themes.get("loose", {}).get("keys", []))},
  }
  by_id = {t["id"]: t for t in out["theme"]}
  for tid, keys in proposal.get("extend", {}).items():
    if tid not in by_id:
      raise ValueError(f"extend: no theme {tid!r}")
    by_id[tid]["keys"] += keys
  for tid, fields in proposal.get("update", {}).items():
    if tid not in by_id or not set(fields) <= set(UPDATABLE):
      raise ValueError(f"update {tid!r}: unknown theme, or fields outside {', '.join(UPDATABLE)}")
    by_id[tid].update(fields)
  for new in proposal.get("themes", []):
    out["theme"].append(
      {
        "id": new["id"],
        "title": new["title"],
        "surface": surface,
        "keys": list(new["keys"]),
        "status": "open",
        "links": [],
        "note": new.get("note", ""),
      }
    )
  out["loose"]["keys"] += proposal.get("loose", [])
  return out


def link_pending(themes: dict, stats: dict[str, dict], min_records: int) -> list[str]:
  """Themes with at least `min_records` records whose state was never checked, or
  that gained a record on a later day than the check."""
  out = []
  for t in themes.get("theme", []):
    st = stats.get(t["id"], {"count": 0, "last_recorded": ""})
    checked = str(t.get("status_checked") or "")
    if st["count"] >= min_records and (not checked or st["last_recorded"][:10] > checked):
      out.append(t["id"])
  return sorted(out)


COST_WEIGHT = {"minor": 1, "detour": 2, "rework": 3, "blocked": 4}
HALF_LIFE_DAYS = 90


def theme_stats(records: list[dict], facets: dict[str, dict], themes: dict) -> dict[str, dict]:
  """theme id → record count, summed cost weight, newest record, repos, cited entity
  ids and a few restatements, over active member records."""
  theme_of = {k: t["id"] for t in themes.get("theme", []) for k in t["keys"]}
  out: dict[str, dict] = {}
  for rec in records:
    f = facets.get(rec["uid"], {})
    tid = theme_of.get(f.get("recurrence_key"))
    if rec["superseded_by"] or tid is None:
      continue
    st = out.setdefault(
      tid, {"count": 0, "cost": 0, "last_recorded": "", "repos": [], "refs": {}, "restatements": []}
    )
    st["count"] += 1
    st["cost"] += COST_WEIGHT.get(f.get("cost", ""), 1)
    st["last_recorded"] = max(st["last_recorded"], rec["recorded_at"])
    st["repos"] = sorted(set(st["repos"]) | {rec["repo"]})
    for ref in rec["refs"]:
      st["refs"][ref] = st["refs"].get(ref, 0) + 1
    if len(st["restatements"]) < 3 and f.get("restatement"):
      st["restatements"].append(f["restatement"])
  return out


def rank_themes(themes: dict, stats: dict[str, dict], today: str) -> list[dict]:
  """Unfixed themes by score: summed cost weight, halved for every HALF_LIFE_DAYS
  since the newest record."""
  out = []
  for t in themes.get("theme", []):
    st = stats.get(t["id"])
    if t["status"] == "fixed" or not st:
      continue
    age = (date.fromisoformat(today) - date.fromisoformat(st["last_recorded"][:10])).days
    out.append(dict(t, **st, score=round(st["cost"] * 0.5 ** (age / HALF_LIFE_DAYS), 1)))
  return sorted(out, key=lambda r: (-r["score"], r["id"]))


THEME_FIELDS = (
  "id",
  "title",
  "surface",
  "status",
  "keys",
  "links",
  "fixed_in",
  "status_checked",
  "evidence",
  "note",
)


def _toml_value(value) -> str:
  if isinstance(value, list):
    return (
      "[]" if not value else "[\n" + "".join(f"  {json.dumps(v, ensure_ascii=False)},\n" for v in value) + "]"
    )
  return json.dumps(str(value), ensure_ascii=False)


def dump_themes(themes: dict) -> str:
  """themes → TOML, fields in a fixed order and one key per line, so diffs stay readable."""
  parts = ["# Themes for the observation ledger (IMP-528). See README.md § Themes.\n"]
  for t in themes.get("theme", []):
    lines = [f"{f} = {_toml_value(t[f])}" for f in THEME_FIELDS if f in t]
    parts.append("[[theme]]\n" + "\n".join(lines) + "\n")
  parts.append(f"[loose]\nkeys = {_toml_value(sorted(themes.get('loose', {}).get('keys', [])))}\n")
  return "\n".join(parts)


def sample(records: list[dict], n: int, seed: int) -> list[dict]:
  """Stratified by repo: one per repo first, then proportional fill."""
  rng = random.Random(seed)
  pool = sorted(records, key=lambda r: r["uid"])
  by_repo: dict[str, list[dict]] = {}
  for rec in pool:
    by_repo.setdefault(rec["repo"], []).append(rec)
  picked = [rng.choice(group) for _, group in sorted(by_repo.items())][:n]
  rest = [r for r in pool if r not in picked]
  picked += rng.sample(rest, max(0, min(n - len(picked), len(rest))))
  return sorted(picked, key=lambda r: (r["repo"], r["uid"]))


# ── imperative shell ────────────────────────────────────────────────────


def load_toml(path: Path) -> dict:
  return tomllib.loads(path.read_text())


def load_themes() -> dict:
  return load_toml(THEMES_PATH) if THEMES_PATH.exists() else {}


def read_jsonl(path: Path) -> list[dict]:
  if not path.exists():
    return []
  return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def write_jsonl(path: Path, rows: list[dict]) -> None:
  path.parent.mkdir(parents=True, exist_ok=True)
  path.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows))


def scan_sources(sources: dict) -> tuple[list[dict], list[dict]]:
  frictions, controls = [], []
  for src in sources["source"]:
    root = (LEDGER_DIR / src["path"]).resolve() / RECORDS_SUBDIR
    if not root.is_dir():
      print(f"warning: {src['name']}: no records at {root}", file=sys.stderr)
      continue
    for path in sorted(root.rglob("*.toml")):
      rec = parse_record(path.read_text(), src["name"])
      (frictions if rec["kind"] == FRICTION_KIND else controls).append(rec)
  return frictions, controls


def cmd_ingest(_args) -> None:
  frictions, controls = scan_sources(load_toml(SOURCES_PATH))
  records = resolve(frictions, controls)
  write_jsonl(RECORDS_CACHE, records)
  active = sum(1 for r in records if not r["superseded_by"])
  print(f"{len(records)} unique friction records ({active} active), {len(controls)} controls")


def cmd_sample(args) -> None:
  active = [r for r in read_jsonl(RECORDS_CACHE) if not r["superseded_by"]]
  for rec in sample(active, args.n, args.seed):
    print(json.dumps({k: rec[k] for k in ("uid", "repo", "summary", "detail")}, ensure_ascii=False))


def cmd_pending(args) -> None:
  records = {r["uid"]: r for r in read_jsonl(RECORDS_CACHE)}
  rows = read_jsonl(ANNOTATIONS)
  todo = list(pending(list(records.values()), rows, load_toml(SCHEMA_PATH)).items())
  if args.sample:
    active = [r for r in records.values() if not r["superseded_by"]]
    chosen = {r["uid"] for r in sample(active, args.sample, args.seed)}
    todo = [t for t in todo if t[0] in chosen]
  if args.limit:
    todo = todo[: args.limit]
  out = Path(args.out)
  out.mkdir(parents=True, exist_ok=True)
  known = annotator_known(rows, load_themes())
  (out / "known.json").write_text(json.dumps(known, indent=1, ensure_ascii=False))
  for i in range(0, len(todo), args.batch_size):
    batch = [
      {
        "uid": uid,
        "content_hash": records[uid]["content_hash"],
        "facets_wanted": facets,
        "repo": records[uid]["repo"],
        "summary": records[uid]["summary"],
        "detail": records[uid]["detail"],
      }
      for uid, facets in todo[i : i + args.batch_size]
    ]
    write_jsonl(out / f"batch-{i // args.batch_size:03d}.jsonl", batch)
  print(f"{len(todo)} records pending → {out}")


def cmd_merge(args) -> None:
  schema = load_toml(SCHEMA_PATH)
  hashes = {r["uid"]: r["content_hash"] for r in read_jsonl(RECORDS_CACHE)}
  now = datetime.now(timezone.utc).isoformat(timespec="seconds")
  rows, parse_errors = parse_lines(Path(args.file).read_text())
  for err in parse_errors:
    print(f"reject {err}", file=sys.stderr)
  accepted, rejected = [], len(parse_errors)
  for row in rows:
    errors = validate(row, schema)
    if hashes.get(row.get("uid")) != row.get("content_hash"):
      errors.append("uid/content_hash does not match the current record")
    if errors:
      rejected += 1
      print(f"reject {row.get('uid')}: {'; '.join(errors)}", file=sys.stderr)
      continue
    versions = {f: schema["facets"][f]["version"] for f in row["facets"]}
    accepted.append(
      {
        "uid": row["uid"],
        "content_hash": row["content_hash"],
        "versions": versions,
        "facets": row["facets"],
        "annotator": args.annotator,
        "annotated_at": now,
      }
    )
  with ANNOTATIONS.open("a") as fh:
    fh.writelines(json.dumps(r, ensure_ascii=False) + "\n" for r in accepted)
  print(f"merged {len(accepted)}, rejected {rejected}")
  if rejected:
    sys.exit(1)


def cmd_db(_args) -> None:
  records = read_jsonl(RECORDS_CACHE)
  facets = current(read_jsonl(ANNOTATIONS))
  names = sorted(load_toml(SCHEMA_PATH)["facets"])
  themes = load_themes()
  theme_of = {k: t["id"] for t in themes.get("theme", []) for k in t["keys"]}
  DB_PATH.unlink(missing_ok=True)
  db = sqlite3.connect(DB_PATH)
  cols = ", ".join(f'"{n}"' for n in names)
  db.execute(
    "create table records (uid primary key, repo, repos, recorded_at, summary, detail, "
    f"refs, command, slice, superseded_by, {cols}, theme)"
  )
  db.execute(
    "create table themes (id primary key, title, surface, status, links, fixed_in, status_checked, note)"
  )
  for t in themes.get("theme", []):
    db.execute(
      "insert into themes values (?, ?, ?, ?, ?, ?, ?, ?)",
      [
        t["id"],
        t["title"],
        t["surface"],
        t["status"],
        json.dumps(t.get("links", [])),
        t.get("fixed_in"),
        str(t.get("status_checked") or "") or None,
        t.get("note", ""),
      ],
    )
  for r in records:
    f = facets.get(r["uid"], {})
    values = [json.dumps(f[n]) if isinstance(f.get(n), list) else f.get(n) for n in names]
    db.execute(
      f"insert into records values ({', '.join('?' * (11 + len(names)))})",
      [
        r["uid"],
        r["repo"],
        json.dumps(r["repos"]),
        r["recorded_at"],
        r["summary"],
        r["detail"],
        json.dumps(r["refs"]),
        r["command"],
        r["slice"],
        r["superseded_by"],
        *values,
        theme_of.get(f.get("recurrence_key")),
      ],
    )
  db.commit()
  print(f"{DB_PATH} — {len(records)} records; query with python3 -c / sqlite3 module")


def cmd_themes_check(_args) -> None:
  surfaces = load_toml(SCHEMA_PATH)["facets"]["surface"]["values"]
  errors = validate_themes(load_themes(), surfaces)
  for err in errors:
    print(err, file=sys.stderr)
  if errors:
    sys.exit(1)
  print("themes.toml ok")


def cmd_themes_pending(args) -> None:
  """One brief per surface: its unplaced keys, and that surface's existing themes."""
  themes = load_themes()
  summary = key_summary(current(read_jsonl(ANNOTATIONS)))
  todo = theme_pending({k: v["count"] for k, v in summary.items()}, themes)
  out = Path(args.out)
  out.mkdir(parents=True, exist_ok=True)
  by_surface: dict[str, list[str]] = {}
  for key in todo:
    by_surface.setdefault(summary[key]["surface"], []).append(key)
  for surface, keys in sorted(by_surface.items()):
    brief = {
      "surface": surface,
      "themes": [
        {k: t[k] for k in ("id", "title", "keys")} for t in themes.get("theme", []) if t["surface"] == surface
      ],
      "keys": [
        dict(key=k, **{f: summary[k][f] for f in ("count", "restatement")})
        for k in sorted(keys, key=lambda k: (-summary[k]["count"], k))
      ],
    }
    (out / f"{surface}.json").write_text(json.dumps(brief, indent=1, ensure_ascii=False))
    print(f"{surface:14} {len(keys):4} keys, {sum(summary[k]['count'] for k in keys):4} records")


def cmd_themes_merge(args) -> None:
  """Validate a clustering or linking proposal against themes.toml, then write it.
  Every updated theme is stamped `status_checked` today."""
  surfaces = load_toml(SCHEMA_PATH)["facets"]["surface"]["values"]
  summary = key_summary(current(read_jsonl(ANNOTATIONS)))
  proposal = json.loads(Path(args.file).read_text())
  today = datetime.now(timezone.utc).date().isoformat()
  for tid, fields in proposal.get("update", {}).items():
    fields.setdefault("status_checked", today)
    if tid in proposal.get("evidence", {}):
      fields.setdefault("evidence", proposal["evidence"][tid])
  merged = merge_themes(load_themes(), proposal, args.surface)
  errors = validate_themes(merged, surfaces)
  placed = {k for t in merged["theme"] for k in t["keys"]} | set(merged["loose"]["keys"])
  errors += [f"unknown key {k!r}" for k in sorted(placed - summary.keys())]
  if errors:
    print("\n".join(errors), file=sys.stderr)
    sys.exit(1)
  THEMES_PATH.write_text(dump_themes(merged))
  left = [k for k in theme_pending({k: 1 for k in summary}, merged) if summary[k]["surface"] == args.surface]
  pending_note = f"; {len(left)} {args.surface} keys still pending" if args.surface else ""
  print(
    f"merged {len(proposal.get('themes', []))} new, {len(proposal.get('extend', {}))} extended, "
    f"{len(proposal.get('loose', []))} loose, {len(proposal.get('update', {}))} updated{pending_note}"
  )


def _doctrine(*args: str) -> str:
  return subprocess.run(["doctrine", *args], capture_output=True, text=True, check=False).stdout


def search_candidates(entry: dict, limit: int = 8) -> list[str]:
  """Backlog and slice hits for a theme's title and lead key (reviews excluded)."""
  seen: dict[str, str] = {}
  for query in (entry["title"], entry["keys"][0].replace("-", " ")):
    try:
      hits = json.loads(_doctrine("search", "-f", "json", "--no", "RV", "--limit", "6", query))["results"]
    except (json.JSONDecodeError, KeyError):
      hits = []
    for h in hits:
      seen.setdefault(h["id"], f"{h['id']} [{h['status']}] {h['title']}")
  return [c for c in seen.values() if not c.startswith(SELF_ID)][:limit]


def cited_heads(refs: dict[str, int], top: int = 4) -> list[str]:
  """The ids a theme's records cite most, each with its title and status line."""
  out = []
  for ref, n in sorted(refs.items(), key=lambda kv: -kv[1])[:top]:
    head = _doctrine("show", ref).splitlines()[:2]
    out.append(f"{ref} ×{n}: {' / '.join(head) if head else 'not found'}")
  return out


def cmd_themes_link_pending(args) -> None:
  """One brief per surface of themes whose links and status need (re)checking,
  with `doctrine search` candidates and the cited ids resolved."""
  themes = load_themes()
  stats = theme_stats(read_jsonl(RECORDS_CACHE), current(read_jsonl(ANNOTATIONS)), themes)
  todo = set(link_pending(themes, stats, args.min))
  out = Path(args.out)
  out.mkdir(parents=True, exist_ok=True)
  by_surface: dict[str, list[dict]] = {}
  for t in themes.get("theme", []):
    if t["id"] in todo:
      st = stats[t["id"]]
      entry = {k: t.get(k) for k in ("id", "title", "note", "status", "links", "fixed_in", "keys")}
      entry.update(st, last_recorded=st["last_recorded"][:10])
      entry["candidates"] = search_candidates(entry)
      entry["cited"] = cited_heads(entry.pop("refs"))
      by_surface.setdefault(t["surface"], []).append(entry)
  for surface, entries in sorted(by_surface.items()):
    entries.sort(key=lambda e: -e["count"])
    (out / f"link-{surface}.json").write_text(json.dumps(entries, indent=1, ensure_ascii=False))
    print(f"{surface:14} {len(entries):4} themes, {sum(e['count'] for e in entries):4} records")


def _theme_rows(rows: list[dict]) -> list[str]:
  head = [
    "| # | score | records | repos | newest | status | links | theme |",
    "|---|---|---|---|---|---|---|---|",
  ]
  return head + [
    f"| {i} | {r['score']} | {r['count']} | {len(r['repos'])} | {r['last_recorded'][:10]} | {r['status']} "
    f"| {', '.join(r.get('links', []))} | `{r['id']}` — {r['title']} |"
    for i, r in enumerate(rows, start=1)
  ]


def cmd_themes_report(args) -> None:
  """Markdown report: unfixed themes ranked, then the backlog gaps and recurrences."""
  themes = load_themes()
  stats = theme_stats(read_jsonl(RECORDS_CACHE), current(read_jsonl(ANNOTATIONS)), themes)
  ranked = rank_themes(themes, stats, args.today)
  by_status: dict[str, int] = {}
  for t in themes.get("theme", []):
    by_status[t["status"]] = by_status.get(t["status"], 0) + 1
  unchecked = [r for r in ranked if not r.get("status_checked")]
  unlinked = [r for r in ranked if r.get("status_checked") and r["status"] == "open" and not r.get("links")]
  recurred = [r for r in ranked if r["status"] == "open" and r.get("links")]
  fixed = [t for t in themes.get("theme", []) if t["status"] == "fixed"]
  lines = [
    f"# Observation themes — {args.today}",
    "",
    "Generated by `obs_ledger.py themes report`. Score = summed cost weight (minor 1, detour 2,",
    f"rework 3, blocked 4), halved every {HALF_LIFE_DAYS} days since the theme's newest record.",
    "",
    f"Themes: {len(themes.get('theme', []))} ("
    + ", ".join(f"{n} {s}" for s, n in sorted(by_status.items()))
    + f"); themed records: {sum(st['count'] for st in stats.values())}.",
    "",
    f"## Unfixed themes, top {args.top}",
    "",
    *_theme_rows(ranked[: args.top]),
    "",
    "## Open with no backlog link",
    "",
    "Checked against the backlog; nothing addresses these. Candidates for new items.",
    f"{len(unchecked)} smaller themes were never checked (`themes link-pending --min`).",
    "",
    *_theme_rows(unlinked),
    "",
    "## Open with a link: the linked fix landed, records continued",
    "",
    "Either a regression, an incomplete fix, or client repos on an older binary",
    "(records carry no version; IMP-529). Each theme's `evidence` says which.",
    "",
    *_theme_rows(recurred),
    "",
    "## Fixed",
    "",
    *[
      f"- `{t['id']}` — fixed in {t['fixed_in']} ({stats.get(t['id'], {}).get('count', 0)} records)"
      for t in fixed
    ],
    "",
  ]
  Path(args.out).write_text("\n".join(lines))
  print(
    f"{args.out}: {len(ranked)} unfixed, {len(unlinked)} unlinked, {len(recurred)} recurred, {len(fixed)} fixed"
  )


def cmd_stats(_args) -> None:
  records = read_jsonl(RECORDS_CACHE)
  by_repo: dict[str, int] = {}
  for r in records:
    by_repo[r["repo"]] = by_repo.get(r["repo"], 0) + 1
  for repo, n in sorted(by_repo.items(), key=lambda kv: -kv[1]):
    print(f"{repo:28} {n}")
  todo = pending(records, read_jsonl(ANNOTATIONS), load_toml(SCHEMA_PATH))
  print(f"pending annotation: {len(todo)} of {len(records)}")


def main(argv: list[str] | None = None) -> None:
  p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
  sub = p.add_subparsers(dest="cmd", required=True)
  sub.add_parser("ingest").set_defaults(fn=cmd_ingest)
  s = sub.add_parser("sample")
  s.add_argument("n", type=int)
  s.add_argument("--seed", type=int, default=0)
  s.set_defaults(fn=cmd_sample)
  pe = sub.add_parser("pending")
  pe.add_argument("--out", required=True)
  pe.add_argument("--batch-size", type=int, default=25)
  pe.add_argument("--limit", type=int, default=0)
  pe.add_argument("--sample", type=int, default=0, help="restrict to a stratified sample of N")
  pe.add_argument("--seed", type=int, default=0)
  pe.set_defaults(fn=cmd_pending)
  m = sub.add_parser("merge")
  m.add_argument("file")
  m.add_argument("--annotator", required=True)
  m.set_defaults(fn=cmd_merge)
  sub.add_parser("db").set_defaults(fn=cmd_db)
  sub.add_parser("stats").set_defaults(fn=cmd_stats)
  th = sub.add_parser("themes").add_subparsers(dest="themes_cmd", required=True)
  th.add_parser("check").set_defaults(fn=cmd_themes_check)
  tp = th.add_parser("pending")
  tp.add_argument("--out", required=True)
  tp.set_defaults(fn=cmd_themes_pending)
  tm = th.add_parser("merge")
  tm.add_argument("file")
  tm.add_argument("--surface", default="", help="required when the proposal adds themes")
  tm.set_defaults(fn=cmd_themes_merge)
  tl = th.add_parser("link-pending")
  tl.add_argument("--out", required=True)
  tl.add_argument("--min", type=int, default=3, help="smallest theme worth linking")
  tl.set_defaults(fn=cmd_themes_link_pending)
  tr = th.add_parser("report")
  tr.add_argument("--out", required=True)
  tr.add_argument("--today", default=datetime.now(timezone.utc).date().isoformat())
  tr.add_argument("--top", type=int, default=40)
  tr.set_defaults(fn=cmd_themes_report)
  args = p.parse_args(argv)
  args.fn(args)


if __name__ == "__main__":
  main()
