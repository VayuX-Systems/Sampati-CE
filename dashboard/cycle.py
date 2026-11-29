# SPDX-License-Identifier: AGPL-3.0
"""The full compliance cycle, runnable headless for cron.

    collect every enabled platform plugin live, then run the evaluation.

This is exactly what a human does across the dashboard (Plugins -> Collect
live, then Overview -> Run evaluation) but in one shot, writing to the same
database the UI reads from.  It exits 0 on a completed cycle and 1 if the
evaluation step fails, so a cron wrapper can alert on failure.

Usage:
    python -m dashboard.cycle            # run once, then exit
    python -m dashboard.cycle --loop     # run every night at 00:00 (Asia/Kolkata)
"""

from __future__ import annotations

import sys
import time
from datetime import datetime, timedelta
from pathlib import Path

from . import db, host, registry, protocol
from .config import CONFIG
from .registry import Plugin


def _collect_one(conn, row) -> dict:
    """Live-collect one platform plugin and store its evidence."""
    plugin = Plugin(
        kind=row["kind"], key=row["key"], name=row["name"],
        directory=Path(row["directory"]), entrypoint=row["entrypoint"],
        protocol_version=row["protocol"],
        inputs=db.jloads(row["inputs"]), sources=db.jloads(row["sources"]),
        methods=db.jloads(row["methods"], ["describe", "collect"]),
    )
    stored = db.jloads(row["config"] or "{}", {})
    result = host.call(plugin, host.protocol.METHOD_COLLECT, {"mode": "live"}, stored)
    batch_id = db.new_id("bt")
    facts = result.get("facts") or {}
    source_types = list(facts.keys())
    total = sum(len(v or []) for v in facts.values())
    conn.execute("""INSERT INTO evidence_batches
       (id, plugin_id, collected_at, environment, mode, record_count, source_types, duration_ms)
       VALUES (?,?,?,?,?,?,?,?)""",
       (batch_id, row["id"], db.now(), "production", "live", total,
        db.jdumps(source_types), result.get("_duration_ms", 0)))
    for source, rows in facts.items():
        for rec in rows:
            ext = rec.get("external_id", rec.get("id", ""))
            db.upsert_evidence_record(
                conn, batch_id, source, ext,
                rec.get("captured_at", db.now()),
                db.jdumps(rec.get("data", {})),
                existing_id=db.new_id("er"),
            )
    conn.execute("UPDATE plugins SET last_run_at=?, last_status='ok' WHERE id=?",
                 (db.now(), row["id"]))
    conn.commit()
    return {"key": row["key"], "records": total}


def collect_all() -> dict:
    """Live-collect every enabled platform plugin.  Failures are logged, not fatal."""
    report = {"collected": [], "failed": []}
    with db.connect() as conn:
        rows = conn.execute(
            "SELECT * FROM plugins WHERE kind='platform' AND enabled=1 ORDER BY key"
        ).fetchall()
        for row in rows:
            try:
                report["collected"].append(_collect_one(conn, row))
            except host.PluginFailure as exc:
                with db.connect() as conn2:
                    conn2.execute(
                        "UPDATE plugins SET last_run_at=?, last_status=?, last_error=?, last_error_at=? WHERE id=?",
                        (db.now(), exc.kind, str(exc), db.now(), row["id"]))
                    conn2.commit()
                report["failed"].append({"key": row["key"], "error": str(exc), "kind": exc.kind})
    return report


def evaluate(trigger: str = "cron") -> dict:
    """Run the compliance evaluation over all enabled compliance plugins."""
    from .engine import run_evaluation
    from .registry import discover_all

    compliance = discover_all()[protocol.KIND_COMPLIANCE]
    plugin_objects = [
        Plugin(kind=p.kind, key=p.key, name=p.name, directory=p.directory,
               entrypoint=p.entrypoint, protocol_version=p.protocol_version,
               methods=p.methods)
        for p in compliance
    ]
    with db.connect() as conn:
        # keep the registry in sync so controls/plugins reflect the disk
        registry.sync_plugins(conn)
        summary = run_evaluation(conn, plugin_objects, trigger=trigger)
    return summary


def run_cycle() -> dict:
    """Collect everything live, then evaluate.  Returns a combined report."""
    print(f"[cycle] {datetime.now().isoformat(timespec='seconds')} — start", file=sys.stderr)
    collect_report = collect_all()
    print(f"[cycle] collected: {collect_report['collected']}", file=sys.stderr)
    if collect_report["failed"]:
        print(f"[cycle] failed: {collect_report['failed']}", file=sys.stderr)

    eval_report = evaluate(trigger="cron")
    print(f"[cycle] evaluated: {eval_report}", file=sys.stderr)
    return {
        "collected": collect_report["collected"],
        "failed": collect_report["failed"],
        "evaluation": eval_report,
    }


# ---------------------------------------------------------------------------
# --loop: run on schedule at local 00:00 without a separate cron daemon
# ---------------------------------------------------------------------------

def _seconds_until_midnight() -> int:
    now = datetime.now()
    next_mid = (now + timedelta(days=1)).replace(hour=0, minute=0, second=0, microsecond=0)
    return int((next_mid - now).total_seconds())


def run_loop() -> None:
    """Run once at startup, then every midnight.  For use when a system cron
    is not available; prefer a real cron entry if one is."""
    while True:
        try:
            run_cycle()
        except Exception as exc:  # noqa: BLE001 — the loop must survive a bad run
            print(f"[cycle] error: {exc}", file=sys.stderr)
        wait = _seconds_until_midnight()
        print(f"[cycle] next run in {wait}s (~{(wait / 3600):.1f}h)", file=sys.stderr)
        time.sleep(wait)


def main(argv: list[str] | None = None) -> int:
    argv = argv if argv is not None else sys.argv[1:]
    if "--loop" in argv:
        run_loop()
        return 0
    report = run_cycle()
    # non-zero exit only if the evaluation step is missing — the dashboard
    # itself should be reachable and produce a result.
    return 0 if "evaluation" in report else 1


if __name__ == "__main__":
    raise SystemExit(main())
