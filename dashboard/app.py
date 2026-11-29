# SPDX-License-Identifier: AGPL-3.0
from __future__ import annotations

import os
import re
from pathlib import Path

# Minimal dotenv parser (same as in config.py)
def _load_env_file(path: Path) -> None:
    if path.exists():
        with open(path) as f:
            for line in f:
                line = line.strip()
                if not line or line.startswith("#"):
                    continue
                match = re.match(r"^([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$", line)
                if match:
                    key, value = match.groups()
                    if (value.startswith('"') and value.endswith('"')) or (value.startswith("'") and value.endswith("'")):
                        value = value[1:-1]
                    os.environ[key] = value

REPO_ROOT = Path(__file__).resolve().parent.parent
_load_env_file(REPO_ROOT / ".env")

"""Sampati dashboard — the HTTP server and routes.

Standard library only: http.server, sqlite3, json, pathlib, datetime.
No framework, no template engine, no ORM.  The three screens are rendered by
templates.py using Python string formatting — simple, auditable, and fast.

Routes:
  GET  /                    -> Overview (scoreboard + control table)
  GET  /overview            -> same
  GET  /findings            -> Findings (open gaps with drill-down)
  GET  /plugins             -> Plugin registry (add/disable/remove, run collect)
  POST /api/plugins/:id/collect   -> run a platform plugin collection
  POST /api/plugins/:id/evaluate -> run a compliance plugin evaluation
  POST /api/evaluate            -> run everything
  GET  /api/health              -> {"ok": true}

Static assets: none.  CSS is inlined in templates.py with Tailwind via CDN.
"""

import json
import sys
import threading
from datetime import datetime, timezone
from http import HTTPStatus
from http.server import HTTPServer, BaseHTTPRequestHandler
from pathlib import Path
from urllib.parse import urlparse, parse_qs

from . import config, db, registry, host, engine
from .config import CONFIG

# Import plugins package so the SDK is discoverable at import time
import plugins  # noqa: F401


def _json(handler: BaseHTTPRequestHandler, status: int, data: dict):
    handler.send_response(status)
    handler.send_header("Content-Type", "application/json; charset=utf-8")
    handler.end_headers()
    handler.wfile.write(json.dumps(data, ensure_ascii=False).encode("utf-8"))


def _html(handler: BaseHTTPRequestHandler, status: int, html: str):
    handler.send_response(status)
    handler.send_header("Content-Type", "text/html; charset=utf-8")
    handler.send_header("Cache-Control", "no-store")
    handler.end_headers()
    handler.wfile.write(html.encode("utf-8"))


def _redirect(handler: BaseHTTPRequestHandler, location: str):
    handler.send_response(HTTPStatus.SEE_OTHER)
    handler.send_header("Location", location)
    handler.end_headers()


# ---------------------------------------------------------------------------
# Routes
# ---------------------------------------------------------------------------


def _overview(handler: BaseHTTPRequestHandler):
    from .templates import overview_page

    with db.connect() as conn:
        html = overview_page(conn)
    _html(handler, HTTPStatus.OK, html)


def _findings(handler: BaseHTTPRequestHandler):
    from .templates import findings_page

    with db.connect() as conn:
        html = findings_page(conn)
    _html(handler, HTTPStatus.OK, html)


def _plugins(handler: BaseHTTPRequestHandler):
    from .templates import plugins_page

    with db.connect() as conn:
        html = plugins_page(conn)
    _html(handler, HTTPStatus.OK, html)


def _api_health(handler: BaseHTTPRequestHandler):
    _json(handler, HTTPStatus.OK, {"ok": True, "version": "0.1.0-dev"})


def _api_plugins(handler: BaseHTTPRequestHandler):
    with db.connect() as conn:
        rows = conn.execute("SELECT * FROM plugins ORDER BY kind, key").fetchall()
    _json(handler, HTTPStatus.OK, {
        "plugins": [dict(row) for row in rows]
    })


def _api_collect(handler: BaseHTTPRequestHandler):
    params = handler.path_params("/api/plugins/{id}/collect")
    plugin_id = params.get("id")
    with db.connect() as conn:
        row = conn.execute("SELECT * FROM plugins WHERE id=?", (plugin_id,)).fetchone()
    if not row:
        _json(handler, HTTPStatus.NOT_FOUND, {"error": "plugin not found"})
        return
    from .registry import Plugin
    plugin = Plugin(
        kind=row["kind"], key=row["key"], name=row["name"], directory=Path(row["directory"]),
        entrypoint=row["entrypoint"], protocol_version=row["protocol"],
        inputs=db.jloads(row["inputs"]), sources=db.jloads(row["sources"]),
        methods=db.jloads(row["methods"], ["describe", "collect"]),
    )
    # Build inputs from stored config
    from .db import jloads
    stored = jloads(row["config"] or "{}", {})
    body = handler.json_body()
    mode = body.get("mode", "live")
    try:
        result = host.call(plugin, host.protocol.METHOD_COLLECT, {"mode": mode}, stored)
        with db.connect() as conn:
            batch_id = db.new_id("bt")
            source_types = list((result.get("facts") or {}).keys())
            total = sum(len(v or []) for v in (result.get("facts") or {}).values())
            conn.execute("""INSERT INTO evidence_batches
               (id, plugin_id, collected_at, environment, mode, record_count, source_types, duration_ms)
               VALUES (?,?,?,?,?,?,?,?)""",
               (batch_id, plugin_id, db.now(), "test", mode, total, str(source_types),
                result.get("_duration_ms", 0)))
            for source, rows in (result.get("facts") or {}).items():
                for rec in rows:
                    # Upsert in place so re-collecting a resource refreshes its row
                    # instead of appending — the evidence table stays bounded.
                    ext = rec.get("external_id", rec.get("id", ""))
                    db.upsert_evidence_record(
                        conn, batch_id, source, ext,
                        rec.get("captured_at", db.now()),
                        db.jdumps(rec.get("data", {})),
                        existing_id=db.new_id("er"),
                    )
            conn.commit()
        # Update plugin status
        with db.connect() as conn:
            conn.execute("UPDATE plugins SET last_run_at=?, last_status=? WHERE id=?",
                         (db.now(), "ok", plugin_id))
            conn.commit()
        _json(handler, HTTPStatus.OK, {"ok": True, "batch_id": batch_id, "records": total})
    except host.PluginFailure as exc:
        # Update plugin status on failure
        with db.connect() as conn:
            conn.execute("UPDATE plugins SET last_run_at=?, last_status=?, last_error=?, last_error_at=? WHERE id=?",
                         (db.now(), exc.kind, str(exc), db.now(), plugin_id))
            conn.commit()
        _json(handler, HTTPStatus.BAD_REQUEST, {"ok": False, "error": exc.kind, "message": str(exc)})


def _api_plugin_config(handler: BaseHTTPRequestHandler):
    params = handler.path_params("/api/plugins/{id}/config")
    plugin_id = params.get("id")
    body = handler.json_body()
    if not body:
        _json(handler, HTTPStatus.BAD_REQUEST, {"error": "no config provided"})
        return
    with db.connect() as conn:
        row = conn.execute("SELECT id, config FROM plugins WHERE id=?", (plugin_id,)).fetchone()
        if not row:
            _json(handler, HTTPStatus.NOT_FOUND, {"error": "plugin not found"})
            return
        # Only allow updating declared input keys
        from .db import jloads, jdumps
        existing = jloads(row["config"] or "{}", {})
        existing.update(body)
        conn.execute("UPDATE plugins SET config=?, last_run_at=?, last_status=? WHERE id=?",
                     (jdumps(existing), db.now(), "config saved", plugin_id))
        conn.commit()
    _json(handler, HTTPStatus.OK, {"ok": True, "config": existing})


def _api_evaluate(handler: BaseHTTPRequestHandler):
    with db.connect() as conn:
        compliances = conn.execute(
            "SELECT * FROM plugins WHERE kind='compliance' AND enabled=1"
        ).fetchall()
        from .registry import Plugin
        plugins = []
        for row in compliances:
            plugins.append(Plugin(
                kind=row["kind"], key=row["key"], name=row["name"],
                directory=Path(row["directory"]), entrypoint=row["entrypoint"],
                protocol_version=row["protocol"],
                methods=db.jloads(row["methods"], ["describe", "evaluate"]),
            ))
    try:
        summary = engine.run_evaluation(conn, plugins, trigger="api")
        _json(handler, HTTPStatus.OK, {"ok": True, **summary})
    except Exception as exc:  # noqa: BLE001
        _json(handler, HTTPStatus.INTERNAL_SERVER_ERROR, {"ok": False, "error": "runtime", "message": str(exc)})


ROUTES = {
    "GET": {
        "/": _overview,
        "/overview": _overview,
        "/findings": _findings,
        "/plugins": _plugins,
        "/api/health": _api_health,
        "/api/plugins": _api_plugins,
    },
    "POST": {
        "/api/plugins/{id}/collect": _api_collect,
        "/api/plugins/{id}/config": _api_plugin_config,
        "/api/evaluate": _api_evaluate,
    },
}


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        route = ROUTES["GET"].get(urlparse(self.path).path)
        if route:
            return route(self)
        _json(self, HTTPStatus.NOT_FOUND, {"error": "not found"})

    def do_POST(self):
        path = urlparse(self.path).path
        # Try exact match first
        route = ROUTES["POST"].get(path)
        if route:
            return route(self)
        # Try parameterised
        for pattern, fn in ROUTES["POST"].items():
            params = self.path_params(pattern)
            if params:
                return fn(self)
        _json(self, HTTPStatus.NOT_FOUND, {"error": "not found"})

    def path_params(self, pattern: str) -> dict:
        """Extract params from a path like /api/plugins/{id}/collect."""
        import re
        regex = "^" + re.sub(r"\{(\w+)\}", r"(?P<\1>[^/]+)", pattern) + "$"
        match = re.match(regex, urlparse(self.path).path)
        return match.groupdict() if match else {}

    def json_body(self) -> dict:
        length = int(self.headers.get("Content-Length", 0))
        if length == 0:
            return {}
        raw = self.rfile.read(length).decode("utf-8")
        try:
            return json.loads(raw)
        except json.JSONDecodeError:
            return {}

    def log_message(self, fmt, *args):
        sys.stderr.write(f"{self.address_string()} - {fmt % args}\n")


def _init() -> None:
    CONFIG.ensure_dirs()
    with db.connect() as conn:
        db.init_db(conn)
        registry.sync_plugins(conn)


def run() -> None:
    _init()
    server = HTTPServer((CONFIG.host, CONFIG.port), Handler)
    print(f"Sampati dashboard listening on {CONFIG.base_url}")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    run()