# SPDX-License-Identifier: MIT
"""The wire contract, and nothing else.

Version 1 of the protocol.  A plugin and the dashboard may be written by people
who have never spoken to each other, so this file is the entire agreement.

Transport
---------
The dashboard starts the plugin as a child process.  It writes one JSON object
to stdin and reads one JSON object from stdout, then waits for exit.  Progress
may be printed before the answer; the dashboard takes the last JSON object that
parses cleanly, so debug output is welcome.

Request
-------
    {
      "protocol": 1,
      "method":   "describe" | "collect" | "evaluate",
      "params":   { ... },
      "plugin":   {"kind": "platform" | "compliance", "key": "aws"}
    }

Response
--------
    {"ok": true,  "result": { ... }}
    {"ok": false, "error": {"kind": "auth"|"config"|"runtime",
                            "message": "...", "detail": "..."}}

Methods by kind
---------------
describe   both       -> manifest; see docs/manifest.md
collect    platform   -> {"facts": {"<source_type>": [record, ...]}}
evaluate   compliance -> {"controls": [control, ...], "framework": "..."}

Calling the wrong method is a *config* error, not a crash.  The SDK raises
NotImplementedError so the dashboard can say "compliance plugins do not collect"
rather than a stack trace.

Evidence record
---------------
    {"id": "bucket-audit-logs", "captured_at": "2026-11-29T10:04:00+00:00",
     "external_id": "sampati-audit-logs", "data": {...}}

`data` is yours to define and should be documented in describe.  Keep values
JSON-native — strings, numbers, booleans, null, lists, objects.  The dashboard
stores `data` as-is and rules read it by path, so a datetime object or a custom
class would silently break a rule.  Prefer ISO 8601 strings for times and be
consistent: `true` matches `eq: true`, `"true"` does not.

Forward compatibility
---------------------
Unknown request fields must be ignored.  Unknown response fields are ignored by
the dashboard.  A plugin that needs a newer protocol should exit with a config
error rather than return partial results.
"""

from __future__ import annotations

import json
import sys

PROTOCOL_VERSION = 1

KIND_PLATFORM = "platform"
KIND_COMPLIANCE = "compliance"
PLUGIN_KINDS = (KIND_PLATFORM, KIND_COMPLIANCE)

METHOD_DESCRIBE = "describe"
METHOD_COLLECT = "collect"
METHOD_EVALUATE = "evaluate"
METHODS = (METHOD_DESCRIBE, METHOD_COLLECT, METHOD_EVALUATE)

STATUS_PASS = "pass"
STATUS_GAP = "gap"
STATUS_UNKNOWN = "unknown"
CONTROL_STATUSES = (STATUS_PASS, STATUS_GAP, STATUS_UNKNOWN)

ERROR_AUTH = "auth"
ERROR_CONFIG = "config"
ERROR_RUNTIME = "runtime"
ERROR_KINDS = (ERROR_AUTH, ERROR_CONFIG, ERROR_RUNTIME)


class PluginFailure(Exception):
    """Raise to report a typed failure the dashboard can display.

    Use ERROR_AUTH when credentials are missing or rejected, so the Plugins page
    can say "check the token" instead of "the plugin failed".
    """

    def __init__(self, message: str, kind: str = ERROR_RUNTIME, detail: str = ""):
        super().__init__(message)
        self.kind = kind if kind in ERROR_KINDS else ERROR_RUNTIME
        self.detail = detail


def read_request(text: str) -> dict:
    """Parse a request from stdin.  Raises PluginFailure on junk."""
    text = (text or "").strip()
    if not text:
        raise PluginFailure("empty request", ERROR_CONFIG, "expected one JSON object on stdin")
    try:
        request = json.loads(text)
    except json.JSONDecodeError as exc:
        raise PluginFailure(f"could not parse request: {exc}", ERROR_CONFIG) from exc
    if not isinstance(request, dict):
        raise PluginFailure("request must be a JSON object", ERROR_CONFIG)
    asked = request.get("protocol")
    if asked is not None and asked != PROTOCOL_VERSION:
        raise PluginFailure(
            f"this plugin speaks protocol {PROTOCOL_VERSION}, the dashboard asked for {asked}",
            ERROR_CONFIG,
            "update the plugin or the dashboard",
        )
    return request


def respond_ok(result) -> int:
    sys.stdout.write(json.dumps({"ok": True, "result": result}, ensure_ascii=False))
    sys.stdout.flush()
    return 0


def respond_error(kind: str, message: str, detail: str = "") -> int:
    sys.stdout.write(
        json.dumps(
            {"ok": False, "error": {"kind": kind, "message": message, "detail": detail}},
            ensure_ascii=False,
        )
    )
    sys.stdout.flush()
    return 1
