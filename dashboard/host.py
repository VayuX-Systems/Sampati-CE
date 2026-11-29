# SPDX-License-Identifier: AGPL-3.0
"""Runs a plugin as a separate process and returns its result.

This is the boundary the whole design leans on.  The dashboard never imports
plugin code.  It launches the plugin's entrypoint with the current interpreter,
writes one JSON request to stdin, reads one JSON response from stdout, and is
gone.  Consequences worth stating plainly:

  - a plugin that crashes, loops forever or allocates wildly is killed at its
    deadline and the dashboard records the failure as a plugin error
  - the child inherits a scrubbed environment: no signing secret, no database
    URL, and only the inputs that particular plugin declared
  - platform plugins are the only ones that receive credential values, because
    platform plugins are the only ones that reach outside the machine
  - stdout is capped, so a plugin cannot exhaust memory by printing

Swapping this transport for gRPC, a container runtime or Wasm later means
changing this one file; the protocol in protocol.py is unchanged.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time

from . import protocol
from .config import CONFIG
from .registry import Plugin


class PluginFailure(RuntimeError):
    """A plugin did not produce a usable response."""

    def __init__(self, message: str, kind: str = protocol.ERROR_RUNTIME, detail: str = ""):
        super().__init__(message)
        self.kind = kind
        self.detail = detail


CHILD_ENV_ALLOW = (
    "PATH",
    "LANG",
    "LC_ALL",
    "TZ",
    "HOME",
    "PYTHONHASHSEED",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "REQUESTS_CA_BUNDLE",
)


def _child_env(plugin: Plugin, values: dict | None) -> dict:
    """Build the environment a plugin child gets.

    Deliberately not os.environ.copy().  The dashboard's own secrets - the
    signing key, the database URL - must not be reachable from a plugin, and on
    a managed host many tenants' processes share a machine.
    """
    env = {key: os.environ[key] for key in CHILD_ENV_ALLOW if key in os.environ}
    env["PYTHONIOENCODING"] = "utf-8"
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    env["SAMPATI_PROTOCOL"] = str(protocol.PROTOCOL_VERSION)
    env["SAMPATI_PLUGIN_KIND"] = plugin.kind
    env["SAMPATI_PLUGIN_KEY"] = plugin.key

    # The SDK is a separate artifact, so make it importable without installing
    # anything.  Existing PYTHONPATH entries still apply, which is how a plugin
    # with its own dependencies would resolve them.
    if CONFIG.sdk_path.is_dir():
        existing = os.environ.get("PYTHONPATH", "")
        env["PYTHONPATH"] = (
            os.pathsep.join([str(CONFIG.sdk_path), existing]) if existing else str(CONFIG.sdk_path)
        )

    prefix = plugin.environment_name()
    values = values or {}
    for name in plugin.input_names():
        value = values.get(name)
        if value is None:
            # Fall back to a host environment variable of the same convention,
            # so credentials can be set outside the database.
            value = os.environ.get(f"{prefix}_{name.upper()}")
        if value is None:
            continue
        env[f"{prefix}_{name.upper()}"] = str(value)
    return env


def _limits():
    """Best-effort resource limits for the child.  Silently skipped where the
    platform does not support them, since a prototype has to run anywhere."""
    try:
        import resource

        def apply():
            resource.setrlimit(resource.RLIMIT_CPU, (30, 35))
            resource.setrlimit(resource.RLIMIT_AS, (1024 * 1024 * 1024,) * 2)
            resource.setrlimit(resource.RLIMIT_FSIZE, (64 * 1024 * 1024,) * 2)
            resource.setrlimit(resource.RLIMIT_NPROC, (128, 128))

        return apply
    except (ImportError, ValueError, OSError):
        return None


def call(plugin: Plugin, method: str, params: dict | None = None,
         values: dict | None = None, timeout: int | None = None) -> dict:
    """Invoke one method on one plugin and return its result dict."""
    if not CONFIG.plugins_enabled:
        raise PluginFailure(
            "plugin execution is disabled on this dashboard",
            protocol.ERROR_CONFIG,
            "set SAMPATI_PLUGINS_ENABLED=true to allow it",
        )
    if method not in plugin.methods:
        raise PluginFailure(
            f"{plugin.key} does not implement '{method}'",
            protocol.ERROR_CONFIG,
            "declared methods: " + ", ".join(plugin.methods),
        )

    entry = plugin.path
    if not entry.is_file():
        raise PluginFailure(
            f"{plugin.key}: entrypoint missing",
            protocol.ERROR_CONFIG,
            f"expected {entry}",
        )

    if timeout is None:
        timeout = CONFIG.collect_timeout if method == protocol.METHOD_COLLECT else CONFIG.evaluate_timeout

    request = json.dumps(
        {
            "protocol": protocol.PROTOCOL_VERSION,
            "method": method,
            "params": params or {},
            "plugin": {"kind": plugin.kind, "key": plugin.key},
        },
        ensure_ascii=False,
    )

    started = time.monotonic()
    try:
        completed = subprocess.run(
            [sys.executable, str(entry)],
            input=request,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
            cwd=str(plugin.directory),
            env=_child_env(plugin, values),
            shell=False,
            preexec_fn=_limits(),
        )
    except subprocess.TimeoutExpired as exc:
        raise PluginFailure(
            f"{plugin.key} timed out after {timeout}s",
            protocol.ERROR_RUNTIME,
            "the plugin was killed; check its network calls and deadlines",
        ) from exc
    except OSError as exc:
        raise PluginFailure(f"could not launch {plugin.key}: {exc}", protocol.ERROR_RUNTIME) from exc

    duration_ms = int((time.monotonic() - started) * 1000)
    stdout = completed.stdout or ""

    if len(stdout.encode("utf-8", "replace")) > CONFIG.max_output_bytes:
        raise PluginFailure(
            f"{plugin.key} returned more than {CONFIG.max_output_bytes} bytes",
            protocol.ERROR_RUNTIME,
            "refusing to parse an oversized response",
        )

    payload = _last_json_object(stdout)
    if payload is None:
        stderr = (completed.stderr or "").strip()
        raise PluginFailure(
            f"{plugin.key} printed no JSON response",
            protocol.ERROR_RUNTIME,
            (stderr[-2000:] if stderr else f"exit code {completed.returncode}"),
        )

    if not isinstance(payload, dict) or "ok" not in payload:
        raise PluginFailure(
            f"{plugin.key} returned a malformed response",
            protocol.ERROR_RUNTIME,
            "expected an object with an 'ok' field",
        )

    if not payload["ok"]:
        error = payload.get("error") or {}
        raise PluginFailure(
            str(error.get("message") or f"{plugin.key} reported a failure"),
            str(error.get("kind") or protocol.ERROR_RUNTIME),
            str(error.get("detail") or ""),
        )

    result = payload.get("result")
    if not isinstance(result, dict):
        raise PluginFailure(
            f"{plugin.key} returned a non-object result", protocol.ERROR_RUNTIME
        )
    result["_duration_ms"] = duration_ms
    return result


def _last_json_object(text: str):
    """Pull the final JSON object out of stdout.

    Plugins are allowed to print progress lines before answering, which makes a
    failed collection much easier to debug.  The response is the last object that
    parses cleanly and runs to end of text, found by trying each '{' from the
    right with a forward decoder - so braces inside strings cannot confuse it.
    """
    text = text.strip()
    if not text:
        return None
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        pass

    decoder = json.JSONDecoder()
    for start in (i for i in range(len(text) - 1, -1, -1) if text[i] == "{"):
        try:
            value, end = decoder.raw_decode(text, start)
        except ValueError:
            continue
        if text[end:].strip():
            continue  # trailing junk means this was not the response
        if isinstance(value, dict):
            return value
    return None
