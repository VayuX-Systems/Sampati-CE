# SPDX-License-Identifier: MIT
"""sampati-sdk — write a Sampati plugin, in any language.

The SDK is MIT licensed on purpose, so a company can build a closed plugin for
its own internal systems without adopting the dashboard's copyleft terms.  The
dashboard itself is AGPL-3.0; the two are separate processes that talk over a
documented protocol, so neither license reaches into the other.

A plugin is one executable and one manifest.  It answers three questions:

    describe   who am I, what do I need, what do I produce
    collect    go fetch the data            (platform plugins)
    evaluate   here are my controls         (compliance plugins)

Nothing in this package imports the dashboard, and nothing in the dashboard
imports this package.  That is the whole point.
"""

from .protocol import (
    PROTOCOL_VERSION,
    KIND_PLATFORM,
    KIND_COMPLIANCE,
    STATUS_PASS,
    STATUS_GAP,
    STATUS_UNKNOWN,
    ERROR_AUTH,
    ERROR_CONFIG,
    ERROR_RUNTIME,
    PluginFailure,
    respond_ok,
    respond_error,
)
from .plugin import (
    PlatformPlugin,
    CompliancePlugin,
    record,
    inputs,
    input_value,
    mode,
    require,
    utc_stamp,
    day,
)
from .http import fetch, FetchError
from .yaml import safe_load, safe_load_file, YamlError

__version__ = "0.1.0"

__all__ = [
    "PROTOCOL_VERSION",
    "KIND_PLATFORM",
    "KIND_COMPLIANCE",
    "STATUS_PASS",
    "STATUS_GAP",
    "STATUS_UNKNOWN",
    "ERROR_AUTH",
    "ERROR_CONFIG",
    "ERROR_RUNTIME",
    "PluginFailure",
    "PlatformPlugin",
    "CompliancePlugin",
    "respond_ok",
    "respond_error",
    "record",
    "inputs",
    "input_value",
    "mode",
    "require",
    "utc_stamp",
    "day",
    "fetch",
    "FetchError",
    "safe_load",
    "safe_load_file",
    "YamlError",
    "__version__",
]
