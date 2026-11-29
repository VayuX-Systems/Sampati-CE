# SPDX-License-Identifier: MIT
"""The two plugin bases.  Subclass one, implement one method, call main().

    from sampati_sdk import PlatformPlugin, record

    class Aws(PlatformPlugin):
        key = "aws"
        name = "Amazon Web Services"
        sources = ["aws.s3", "aws.rds"]

        def collect(self, params):
            buckets = list_my_buckets()          # your code
            return {"aws.s3": [record(b["Name"], b) for b in buckets]}

    Aws().main()

That is a complete plugin.  Everything else in this module is plumbing you
should not have to think about.
"""

from __future__ import annotations

import os
import sys
from datetime import datetime, timedelta, timezone

from .protocol import (
    ERROR_CONFIG,
    ERROR_RUNTIME,
    KIND_COMPLIANCE,
    KIND_PLATFORM,
    METHOD_COLLECT,
    METHOD_DESCRIBE,
    METHOD_EVALUATE,
    PluginFailure,
    read_request,
    respond_error,
    respond_ok,
)


# ---------------------------------------------------------------------------
# Helpers plugins reach for
# ---------------------------------------------------------------------------


def utc_stamp() -> str:
    """Now, as an ISO 8601 string with offset.  Use for captured_at."""
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def day(offset_days: int = 0) -> str:
    """A timestamp N days back.  Handy for sample data that must look recent."""
    return (datetime.now(timezone.utc) - timedelta(days=offset_days)).isoformat(
        timespec="seconds"
    )


def record(external_id: str, data: dict, captured_at: str | None = None) -> dict:
    """Build one evidence record.

    `external_id` is the resource's own identifier in the platform — a bucket
    name, a repo slug, a user email.  The dashboard de-duplicates on it so that
    collecting twice does not count the same bucket twice.
    """
    return {
        "id": str(external_id),
        "external_id": str(external_id),
        "captured_at": captured_at or utc_stamp(),
        "data": dict(data or {}),
    }


def inputs() -> dict:
    """This plugin's declared inputs, decoded from the environment.

    The dashboard sets SAMPATI_<KEY>_<INPUT> for every input it has a value for.
    Names are lower-cased here.  Treat the values as secrets: never log them and
    never return them in evidence.
    """
    key = os.environ.get("SAMPATI_PLUGIN_KEY", "").replace("-", "_").upper()
    prefix = f"SAMPATI_{key}_"
    out = {}
    for name, value in os.environ.items():
        if name.startswith(prefix):
            out[name[len(prefix):].lower()] = value
    return out


def input_value(name: str, default=None):
    return inputs().get(name, default)


def mode(default: str = "live") -> str:
    """Collection mode.

    Only live collection is supported: the plugin fetches from the real
    platform using the credentials supplied as inputs.
    """
    return (os.environ.get("SAMPATI_MODE") or default).strip().lower()


def require(name: str, hint: str = "") -> str:
    """An input the plugin cannot work without."""
    value = input_value(name)
    if value in (None, ""):
        raise PluginFailure(
            f"missing input {name!r}",
            ERROR_CONFIG,
            hint or f"set it on the Plugins page for this plugin",
        )
    return value


# ---------------------------------------------------------------------------
# Bases
# ---------------------------------------------------------------------------


class BasePlugin:
    kind = ""
    key = ""
    name = ""
    summary = ""
    version = "0.1.0"
    homepage = ""
    inputs_spec: list = []      # [{name, label, secret, default, required}]

    # --- override these -----------------------------------------------------
    def describe_extra(self) -> dict:
        """Anything extra for the manifest, such as documented source shapes."""
        return {}

    # --- plumbing -----------------------------------------------------------
    def manifest(self) -> dict:
        return {
            "kind": self.kind,
            "key": self.key,
            "name": self.name or self.key,
            "summary": self.summary,
            "version": self.version,
            "homepage": self.homepage,
            "protocol": 1,
            "inputs": list(self.inputs_spec),
            **self.describe_extra(),
        }

    def handle(self, method: str, params: dict) -> dict:
        if method == METHOD_DESCRIBE:
            return self.manifest()
        raise PluginFailure(
            f"{self.key} does not implement '{method}'",
            ERROR_CONFIG,
            f"a {self.kind} plugin implements describe and "
            f"{METHOD_COLLECT if self.kind == KIND_PLATFORM else METHOD_EVALUATE}",
        )

    def main(self, argv=None) -> int:
        """Read a request from stdin, write a response to stdout, exit."""
        argv = sys.argv[1:] if argv is None else argv
        if "--describe" in argv or "-d" in argv:
            import json

            print(json.dumps(self.manifest(), indent=2, ensure_ascii=False))
            return 0

        try:
            request = read_request(sys.stdin.read())
            result = self.handle(request.get("method"), request.get("params") or {})
            return respond_ok(result)
        except PluginFailure as exc:
            return respond_error(exc.kind, str(exc), exc.detail)
        except NotImplementedError as exc:
            return respond_error(ERROR_CONFIG, str(exc) or "method not implemented")
        except Exception as exc:  # noqa: BLE001 - the boundary must not leak a traceback
            detail = ""
            if os.environ.get("SAMPATI_PLUGIN_DEBUG"):
                import traceback

                detail = traceback.format_exc()
            return respond_error(
                ERROR_RUNTIME, f"{self.key or 'plugin'}: {type(exc).__name__}: {exc}", detail
            )


class PlatformPlugin(BasePlugin):
    """Fetches data from one platform and returns evidence.

    Implement `collect`.  Do not evaluate anything here: deciding whether a
    finding is a gap belongs to a compliance plugin, which is what lets a new
    framework be added without touching a single connector.
    """

    kind = KIND_PLATFORM
    sources: list = []          # source types this plugin emits

    def collect(self, params: dict) -> dict:
        """Return {source_type: [record, ...]}."""
        raise NotImplementedError

    def describe_extra(self) -> dict:
        return {"sources": list(self.sources)}

    def handle(self, method: str, params: dict) -> dict:
        if method == METHOD_DESCRIBE:
            return self.manifest()
        if method == METHOD_COLLECT:
            facts = self.collect(params) or {}
            if not isinstance(facts, dict):
                raise PluginFailure(
                    "collect() must return {source_type: [record, ...]}", ERROR_RUNTIME
                )
            total = sum(len(rows or []) for rows in facts.values())
            return {"facts": facts, "summary": {"records": total}}
        return super().handle(method, params)


class CompliancePlugin(BasePlugin):
    """Declares a framework's controls and the rules that verify them.

    Implement `controls`.  A compliance plugin holds no credentials and reaches
    no network — it is reviewable as data, which is why rule changes are plugin
    updates rather than core changes.
    """

    kind = KIND_COMPLIANCE
    framework = ""
    control_ids: list = []

    def controls(self, params: dict) -> list:
        """Return [{id, name, objective, references, requires, rules}, ...]."""
        raise NotImplementedError

    def describe_extra(self) -> dict:
        return {"framework": self.framework, "controls": list(self.control_ids)}

    def handle(self, method: str, params: dict) -> dict:
        if method == METHOD_DESCRIBE:
            return self.manifest()
        if method == METHOD_EVALUATE:
            declared = self.controls(params) or []
            if not isinstance(declared, list):
                raise PluginFailure("controls() must return a list", ERROR_RUNTIME)
            return {
                "controls": declared,
                "control_ids": [c.get("id") for c in declared],
                "framework": self.framework,
            }
        return super().handle(method, params)
