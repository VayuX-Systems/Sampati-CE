# SPDX-License-Identifier: AGPL-3.0
"""The plugin contract.  This file is the only thing the dashboard and a plugin
agree on, so everything needed to build a new plugin is readable from here.

Why separate processes
----------------------
A plugin is launched as its own OS process and talks JSON over stdin/stdout.
That gives three properties the in-process alternative does not:

  isolation   a plugin that crashes, leaks or hangs cannot take the dashboard
              down; it is killed at its deadline
  least priv  the child is dropped to a read-only filesystem view, no inherited
              environment, and a redacted environment of its own
  language    a plugin may be Python, Go, a shell script wrapping an existing
              scanner, anything that speaks the protocol

Protocol
--------
Request, one JSON object on stdin:

  {"protocol": 1, "method": "describe" | "collect" | "evaluate", "params": {...}}

Response, one JSON object on stdout:

  {"ok": true,  "result": {...}}
  {"ok": false, "error": {"kind": "auth" | "config" | "runtime", "message": str}}

describe  (both kinds)  -> {"kind", "key", "name", "summary", "inputs", ...}
collect   (platform)    -> {"facts": {source_type: [record, ...]}}
evaluate  (compliance)  -> {"controls": [...], "links": [...], "queries": [...]}

Platform ``collect`` records
---------------------------
Each record is {"id": str, "captured_at": iso8601, "data": {...}}.  ``data`` is
free-form and its shape is whatever that source_type documents in the plugin's
describe output.  Findings never depend on a plugin being importable; a rule
only reads ``data`` by key.

Compliance ``evaluate`` output
------------------------------
controls  [{"id", "name", "objective", "references", "requires": [source_type]}]
links     [{"control_id", "label", "template", "window_days"}]
queries   [{"control_id", "injects", "query": {"source", "where", "project"}}]

``query`` is a small declarative filter rather than Python, so the dashboard can
run it, log it and show an auditor which evidence answered which control.
``where`` is {"path": [...], "op": ..., "value": ...} with ops in OP_FUNCS.

Adding a plugin without touching the dashboard
---------------------------------------------
Drop a directory containing plugin.yaml (and code) into plugins/platform/ or
plugins/compliance/.  The registry picks it up on the next load.
"""

from __future__ import annotations

PROTOCOL_VERSION = 1

KIND_PLATFORM = "platform"
KIND_COMPLIANCE = "compliance"
PLUGIN_KINDS = (KIND_PLATFORM, KIND_COMPLIANCE)

METHOD_DESCRIBE = "describe"
METHOD_COLLECT = "collect"
METHOD_EVALUATE = "evaluate"

STATUS_PASS = "pass"
STATUS_GAP = "gap"
STATUS_UNKNOWN = "unknown"
CONTROL_STATUSES = (STATUS_PASS, STATUS_GAP, STATUS_UNKNOWN)

# Finding states.  A finding is a gap that someone owns.
FINDING_OPEN = "open"
FINDING_RESOLVED = "resolved"
FINDING_ACCEPTED = "accepted"

ERROR_AUTH = "auth"
ERROR_CONFIG = "config"
ERROR_RUNTIME = "runtime"

# ---------------------------------------------------------------------------
# Query language: the subset the verification engine is allowed to run.
# Keeping it declarative means rules are reviewable as data, and a plugin
# cannot smuggle arbitrary code into an evaluation.
# ---------------------------------------------------------------------------

OP_EQ = "eq"
OP_NE = "ne"
OP_LT = "lt"
OP_LTE = "lte"
OP_GT = "gt"
OP_GTE = "gte"
OP_IN = "in"
OP_NOT_IN = "not_in"
OP_ANY = "any"          # at least one list element satisfies the inner predicate
OP_ALL = "all"          # every list element satisfies the inner predicate
OP_NONE = "none"        # no list element satisfies the inner predicate
OP_EXISTS = "exists"    # path is present and not null
OP_MISSING = "missing"
OP_TRUTHY = "truthy"

QUANTIFIER_OPS = frozenset({OP_ANY, OP_ALL, OP_NONE})
NO_VALUE_OPS = frozenset({OP_EXISTS, OP_MISSING, OP_TRUTHY})
ALL_OPS = frozenset(
    {OP_EQ, OP_NE, OP_LT, OP_LTE, OP_GT, OP_GTE, OP_IN, OP_NOT_IN}
    | QUANTIFIER_OPS
    | NO_VALUE_OPS
)


def _as_list(value):
    if isinstance(value, (list, tuple)):
        return list(value)
    if value is None:
        return []
    return [value]


def _num(value):
    """Coerce for ordering comparisons; booleans are not numbers."""
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return value
    if isinstance(value, str):
        try:
            return float(value)
        except ValueError:
            return None
    return None


def _compare(op: str, actual, spec) -> bool:
    expected = spec.get("value") if isinstance(spec, dict) else spec

    if op == OP_EXISTS:
        return actual is not None
    if op == OP_MISSING:
        return actual is None
    if op == OP_TRUTHY:
        if isinstance(actual, (list, tuple, dict, str)):
            return len(actual) > 0
        return bool(actual)

    if op in (OP_EQ, OP_NE):
        equal = actual == expected
        return equal if op == OP_EQ else not equal

    if op in (OP_IN, OP_NOT_IN):
        members = _as_list(expected)
        hit = any(actual == m for m in members)
        return hit if op == OP_IN else not hit

    if op in QUANTIFIER_OPS:
        items = _as_list(actual)
        inner = spec.get("predicate") or {}
        results = [matches(item, inner) for item in items]
        if op == OP_ANY:
            return any(results)
        if op == OP_ALL:
            return len(results) > 0 and all(results)
        return not any(results)

    # Ordering ops need numbers on both sides; anything else is no match.
    left, right = _num(actual), _num(expected)
    if left is None or right is None:
        return False
    if op == OP_LT:
        return left < right
    if op == OP_LTE:
        return left <= right
    if op == OP_GT:
        return left > right
    if op == OP_GTE:
        return left >= right
    return False


def matches(record, where: dict) -> bool:
    """Does one evidence record satisfy every clause of ``where``?"""
    if not where:
        return True
    for clause in where.get("and", []) or []:
        if not matches(record, clause):
            return False
    for clause in where.get("or", []) or []:
        if matches(record, clause):
            return True
    else:
        if where.get("or"):
            return False

    for key, spec in (where.get("field") or {}).items():
        path = spec.get("path") if isinstance(spec, dict) else None
        if path is None:
            path = spec if isinstance(spec, list) else [key]
        op = (spec.get("op") if isinstance(spec, dict) else None) or OP_TRUTHY
        if op not in ALL_OPS:
            return False
        if not _compare(op, dig(record, path), spec):
            return False
    return True


def dig(record, path):
    """Walk a list of keys (and integer indices) through nested data."""
    cursor = record
    for step in path or []:
        if isinstance(cursor, dict):
            if step not in cursor:
                return None
            cursor = cursor[step]
        elif isinstance(cursor, list):
            index = _num(step)
            if index is None:
                return None
            index = int(index)
            if index >= len(cursor):
                return None
            cursor = cursor[index]
        else:
            return None
    return cursor


def select(records, query: dict):
    """Run a declarative query over evidence records.

    Returns list of projected dicts; ``project`` maps output name to a path.
    With no project, returns the matching records themselves.
    """
    where = (query or {}).get("where") or {}
    project = (query or {}).get("project") or {}
    out = []
    for record in records:
        if not matches(record, where):
            continue
        if project:
            out.append({name: dig(record, path) for name, path in project.items()})
        else:
            out.append(record)
    return out


def envelope(method: str, params: dict | None = None) -> str:
    """Serialise a request for a plugin's stdin."""
    import json

    return json.dumps(
        {"protocol": PROTOCOL_VERSION, "method": method, "params": params or {}},
        ensure_ascii=False,
    )


def ok(result) -> str:
    import json

    return json.dumps({"ok": True, "result": result}, ensure_ascii=False)


def fail(kind: str, message: str) -> str:
    import json

    return json.dumps(
        {"ok": False, "error": {"kind": kind, "message": message}}, ensure_ascii=False
    )
