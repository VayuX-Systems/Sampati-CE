# SPDX-License-Identifier: AGPL-3.0
"""The verification engine: evidence in, control statuses out.

Three states, not two, and the distinction matters to an auditor:

  pass     evidence exists and satisfies every rule for the control
  gap      evidence exists and contradicts a rule — a real finding
  unknown  no usable evidence in the window: not collected, or stale

Calling a missing collection a "gap" would be the most damaging error this tool
could make, because it turns an operational problem into a claimed compliance
failure.  So unknown never collapses into gap, and the Overview says so.

A rule is data, not Python.  It names a source, an optional filter, a mode and a
predicate, which means rules are reviewable in a pull request and a plugin
cannot smuggle arbitrary code into an evaluation.
"""

from __future__ import annotations

import json
from datetime import datetime, timedelta, timezone

from . import protocol
from .db import connect, jdumps, jloads, new_id, now
from .host import call as host_call
from .protocol import dig, select


def _parse(ts: str):
    if not ts:
        return None
    try:
        value = datetime.fromisoformat(ts.replace("Z", "+00:00"))
    except ValueError:
        return None
    if value.tzinfo is None:
        value = value.replace(tzinfo=timezone.utc)
    return value


def in_window(captured_at: str, window_days: int, ref: datetime) -> bool:
    if not window_days or window_days <= 0:
        return True
    stamp = _parse(captured_at)
    if stamp is None:
        return False
    return stamp >= ref - timedelta(days=window_days)


def _records(conn, source: str) -> list:
    rows = conn.execute(
        """
        SELECT r.id, r.source_type, r.external_id, r.captured_at, r.data,
               b.plugin_id, b.id AS batch_id, b.collected_at, b.mode, p.key AS plugin_key
        FROM evidence_records r
        JOIN evidence_batches b ON b.id = r.batch_id
        JOIN plugins p ON p.id = b.plugin_id
        WHERE r.source_type = ?
        ORDER BY r.captured_at DESC
        """,
        (source,),
    ).fetchall()
    out = []
    for row in rows:
        stored = jloads(row["data"], {}) or {}
        # The protocol format is {id, external_id, captured_at, data: {...}}
        # Some old records may be just the inner data. Handle both.
        if "data" in stored and isinstance(stored["data"], dict):
            record = stored  # full protocol format
        else:
            # Legacy: stored was just the inner data
            record = {"data": stored}
        record.setdefault("id", row["id"])
        record.setdefault("external_id", row["external_id"])
        record.setdefault("captured_at", row["captured_at"])
        record["_meta"] = {
            "record_id": row["id"],
            "batch_id": row["batch_id"],
            "plugin_key": row["plugin_key"],
            "captured_at": row["captured_at"],
            "external_id": row["external_id"],
            "mode": row["mode"],
        }
        out.append(record)
    return out


def _latest_per_key(records: list, key_path: list) -> list:
    """Keep only the freshest record per identity.

    Collections are append-only, so re-collecting the same bucket twice must not
    double-count it.  Plugins that emit snapshots set a stable key path — usually
    the resource id — and the engine dedupes on it.
    """
    seen: dict = {}
    for record in records:
        identity = dig(record, key_path)
        if identity is None:
            identity = record.get("_meta", {}).get("record_id")
        marker = record.get("_meta", {}).get("captured_at") or ""
        if identity not in seen or marker >= seen[identity].get("_meta", {}).get("captured_at", ""):
            seen[identity] = record
    return [seen[k] for k in sorted(seen, key=lambda v: str(v))]


def evaluate_rule(conn, rule: dict, ref: datetime) -> dict:
    """Run one rule and return its verdict plus the evidence behind it."""
    source = str(rule.get("source") or "")
    mode = str(rule.get("mode") or "all")
    window = int(rule.get("window_days") or 0)
    label = str(rule.get("label") or f"{source} check")
    # A platform-neutral noun for the rationale sentence.  The rule's `unit`
    # (e.g. "data store", "audit log") keeps the auditor-facing text generic so
    # the narrative does not name a vendor; fall back to the source's last
    # segment only when a unit is not declared.
    unit = str(rule.get("unit") or source.split(".")[-1] or "item")

    if not source:
        return {
            "status": protocol.STATUS_UNKNOWN,
            "label": label,
            "reason": "rule has no source",
            "show": [],
            "failing": [],
            "counts": {},
        }

    every = _records(conn, source)
    key_path = rule.get("key_path") or ["id"]
    fresh = _latest_per_key(every, key_path)

    if not fresh:
        return {
            "status": protocol.STATUS_UNKNOWN,
            "label": label,
            "reason": "no evidence collected for this check yet",
            "hint": f"run the platform plugin that provides {source}",
            "show": [],
            "failing": [],
            "counts": {"total": 0},
        }

    in_scope = [r for r in fresh if in_window(r["_meta"]["captured_at"], window, ref)]
    if not in_scope:
        newest = max(r["_meta"]["captured_at"] for r in fresh)
        return {
            "status": protocol.STATUS_UNKNOWN,
            "label": label,
            "reason": f"evidence is older than the {window}-day window (newest {newest[:10]}) — re-collect",
            "hint": "re-collect",
            "show": [],
            "failing": [],
            "counts": {"total": len(fresh)},
        }

    # "filter" narrows what is in scope (only buckets holding personal data);
    # "assert" is the condition the control requires of everything in scope.
    scope = in_scope
    if rule.get("filter"):
        scope = [r for r in scope if protocol.matches(r, rule["filter"])]

    predicate = rule.get("assert") or {}
    if predicate:
        satisfied = [r for r in scope if protocol.matches(r, predicate)]
        marked = {id(r) for r in satisfied}
        failed = [r for r in scope if id(r) not in marked]
    else:
        satisfied, failed = list(scope), []

    project = rule.get("show") or rule.get("project") or {}
    show = select(satisfied, {"project": project}) if project else [
        {"id": r.get("id"), **{k: v for k, v in (r.get("data") or {}).items() if not isinstance(v, (dict, list))}}
        for r in satisfied
    ]
    failing = select(failed, {"project": project}) if project else [
        {"id": r.get("id"), **{k: v for k, v in (r.get("data") or {}).items() if not isinstance(v, (dict, list))}}
        for r in failed
    ]

    counts = {"total": len(scope), "satisfied": len(satisfied), "failed": len(failed)}
    status = protocol.STATUS_PASS
    reason = ""

    if mode == "all":
        if not scope:
            status, reason = protocol.STATUS_UNKNOWN, f"nothing in scope for this check"
        elif failed:
            status, reason = (
                protocol.STATUS_GAP,
                f"{len(failed)} of {len(scope)} {unit} fail this check",
            )
        else:
            reason = f"all {len(scope)} in scope satisfy the check"
    elif mode == "any":
        if satisfied:
            reason = f"{len(satisfied)} of {len(scope)} {unit} satisfy the check"
        else:
            status, reason = protocol.STATUS_GAP, f"nothing satisfies this check"
    elif mode == "none":
        if failed:
            status, reason = (
                protocol.STATUS_GAP,
                f"{len(failed)} of {len(scope)} {unit} should not exist",
            )
        else:
            reason = f"none of {len(scope)} {unit} match the unwanted condition"
    elif mode == "count":
        constraint = rule.get("count") or {}
        holds = protocol._compare(
            str(constraint.get("op") or "lte"), len(scope), {"value": constraint.get("value")}
        )
        if holds:
            reason = f"{len(scope)} match; the limit is {_limit_text(constraint)}"
        else:
            status, reason = (
                protocol.STATUS_GAP,
                f"{len(scope)} match; the limit is {_limit_text(constraint)}",
            )
    else:
        status, reason = protocol.STATUS_UNKNOWN, f"unknown rule mode {mode!r}"

    return {
        "status": status,
        "label": label,
        "reason": reason,
        "mode": mode,
        "source": source,
        "show": show[:50],
        "failing": failing[:50],
        "counts": counts,
        "records": (satisfied if status == protocol.STATUS_PASS else failed)[:50],
    }


def _limit_text(constraint: dict) -> str:
    op = str(constraint.get("op") or "lte")
    value = constraint.get("value")
    words = {"lte": "at most", "lt": "fewer than", "gte": "at least", "eq": "exactly"}
    return f"{words.get(op, op)} {value}"


def evaluate_control(conn, control: dict, ref: datetime) -> dict:
    """All rules for one control, then the worst verdict wins."""
    rules = control.get("rules") or []
    if not rules:
        return {
            "status": protocol.STATUS_UNKNOWN,
            "rationale": "the control declares no checks, so nothing has been verified",
            "rules": [],
        }

    results = [evaluate_rule(conn, rule, ref) for rule in rules]
    if any(r["status"] == protocol.STATUS_GAP for r in results):
        status = protocol.STATUS_GAP
    elif any(r["status"] == protocol.STATUS_UNKNOWN for r in results):
        status = protocol.STATUS_UNKNOWN
    else:
        status = protocol.STATUS_PASS

    parts = []
    for result in results:
        tail = f" — {result['reason']}" if result.get("reason") else ""
        parts.append(f"{result['label']}{tail}")

    return {
        "status": status,
        "rationale": "; ".join(parts),
        "rules": results,
        "stale": [r for r in results if r["status"] == protocol.STATUS_UNKNOWN],
    }


def severity_for(control: dict, status: str) -> str:
    """Prototype heuristic: gaps on a control with a penalty reference are high."""
    if status != protocol.STATUS_GAP:
        return "low"
    if control.get("severity"):
        return str(control["severity"])
    refs = " ".join(str(r) for r in (control.get("refs") or []))
    return "high" if "r. 4" in refs or "penalt" in refs.lower() else "medium"


def run_evaluation(conn, compliance_plugins: list, trigger: str = "manual",
                   ref: datetime | None = None) -> dict:
    """Evaluate every control from every enabled compliance plugin.

    Writes one run row, a result per control, the evidence rows that answered
    each control, and opens or refreshes findings for the gaps.
    """
    ref = ref or datetime.now(timezone.utc)
    run_id = new_id("run")
    started = now()

    conn.execute(
        "INSERT INTO runs (id, started_at, trigger, plugins) VALUES (?,?,?,?)",
        (run_id, started, trigger, jdumps([p.key for p in compliance_plugins])),
    )

    totals = {protocol.STATUS_PASS: 0, protocol.STATUS_GAP: 0, protocol.STATUS_UNKNOWN: 0}
    evidence_rows = []

    for plugin in compliance_plugins:
        # Ask the plugin for its controls
        try:
            plugin_eval = host_call(plugin, protocol.METHOD_EVALUATE, {})
        except Exception as exc:  # noqa: BLE001
            continue
        controls = plugin_eval.get("controls") or []
        # Look up the plugin's DB id for the controls FK
        prow = conn.execute(
            "SELECT id FROM plugins WHERE kind='compliance' AND key=?", (plugin.key,)
        ).fetchone()
        plugin_db_id = prow["id"] if prow else None
        if not plugin_db_id:
            continue
        for position, control in enumerate(controls):
            verdict = evaluate_control(conn, control, ref)
            status = verdict["status"]
            totals[status] += 1
            full_id = control["id"]

            # Controls must exist for the overview JOIN to work; INSERT OR REPLACE
            # ensures they're present even on the first evaluation run.
            conn.execute(
                """INSERT OR REPLACE INTO controls
                   (id, plugin_id, control_id, name, objective, framework, refs, requires, position)
                   VALUES (?,?,?,?,?,?,?,?,?)""",
                (
                    full_id,
                    plugin_db_id,
                    full_id,
                    control.get("name", ""),
                    control.get("objective", ""),
                    control.get("framework") or plugin_eval.get("framework", ""),
                    str(control.get("refs") or control.get("references") or []),
                    str(control.get("requires") or []),
                    position,
                ),
            )

            conn.execute(
                """INSERT INTO control_results (id, run_id, control_id, status, rationale, checked_at)
                   VALUES (?,?,?,?,?,?)""",
                (new_id("cr"), run_id, full_id, status, verdict["rationale"], started),
            )

            for rule_result in verdict["rules"]:
                for record in rule_result.get("records") or []:
                    meta = record.get("_meta", {})
                    detail = {k: v for k, v in (record.get("data") or {}).items()
                              if not isinstance(v, (dict, list))}
                    evidence_rows.append(
                        (
                            new_id("ce"),
                            run_id,
                            full_id,
                            rule_result.get("source", ""),
                            rule_result.get("label", ""),
                            meta.get("batch_id"),
                            meta.get("record_id"),
                            meta.get("external_id", ""),
                            meta.get("captured_at"),
                            detail,
                        )
                    )

            _sync_finding(conn, full_id, control, status, verdict, run_id, started)

    for row in evidence_rows:
        conn.execute(
            """INSERT INTO control_evidence
               (id, run_id, control_id, source_type, label, batch_id, record_id,
                external_id, collected_at, detail)
               VALUES (?,?,?,?,?,?,?,?,?,?)""",
            (row[0], row[1], row[2], row[3], row[4], row[5], row[6], row[7], row[8],
             jdumps(row[9])),
        )

    conn.execute(
        """UPDATE runs SET finished_at=?, pass_count=?, gap_count=?, unknown_count=?, total=? WHERE id=?""",
        (now(), totals[protocol.STATUS_PASS], totals[protocol.STATUS_GAP],
         totals[protocol.STATUS_UNKNOWN], sum(totals.values()), run_id),
    )
    conn.commit()

    return {
        "run_id": run_id,
        "pass": totals[protocol.STATUS_PASS],
        "gap": totals[protocol.STATUS_GAP],
        "unknown": totals[protocol.STATUS_UNKNOWN],
        "total": sum(totals.values()),
        "started_at": started,
    }


def _sync_finding(conn, control_id: str, control: dict, status: str,
                  verdict: dict, run_id: str, stamp: str) -> None:
    """Findings follow results.  Gap opens or refreshes; pass resolves."""
    existing = conn.execute(
        "SELECT * FROM findings WHERE control_id = ? AND status IN ('open','accepted')",
        (control_id,),
    ).fetchone()

    if status == protocol.STATUS_GAP:
        observed = "; ".join(
            f"{r['label']}: {len(r.get('failing') or [])} failing"
            for r in verdict["rules"]
            if r["status"] == protocol.STATUS_GAP
        )
        if existing:
            conn.execute(
                "UPDATE findings SET last_seen_run=?, last_observed=? WHERE id=?",
                (run_id, observed, existing["id"]),
            )
        else:
            conn.execute(
                """INSERT INTO findings (id, control_id, first_seen_run, last_seen_run, status,
                       severity, note, opened_at, last_observed)
                   VALUES (?,?,?,?,?,?,?,?,?)""",
                (
                    new_id("fd"), control_id, run_id, run_id, protocol.FINDING_OPEN,
                    severity_for(control, status), verdict["rationale"][:500], stamp, observed,
                ),
            )
    elif status == protocol.STATUS_PASS and existing:
        conn.execute(
            "UPDATE findings SET status=?, resolved_at=?, last_seen_run=? WHERE id=?",
            (protocol.FINDING_RESOLVED, stamp, run_id, existing["id"]),
        )
