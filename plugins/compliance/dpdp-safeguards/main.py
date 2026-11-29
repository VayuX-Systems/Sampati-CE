# SPDX-License-Identifier: AGPL-3.0
"""DPDP safeguards compliance plugin.

Reads controls from controls.yaml and returns them as the evaluate() response.
The rules are data, so a privacy reviewer can read and change them without
touching Python.
"""

from __future__ import annotations

import sys
from pathlib import Path

sdk_root = Path(__file__).resolve().parents[3] / "sampati-sdk" / "src"
if sdk_root.is_dir() and str(sdk_root) not in sys.path:
    sys.path.insert(0, str(sdk_root))

from sampati_sdk import CompliancePlugin, PluginFailure, safe_load_file  # noqa: E402


class DpdpSafeguards(CompliancePlugin):
    key = "dpdp-safeguards"
    name = "DPDP safeguards"
    framework = "DPDP Act, 2023 (security safeguards)"
    version = "0.1.0"
    homepage = "https://github.com/vayux-systems/sampati-plugins-dpdp"
    inputs_spec = [
        {"name": "org_slug", "label": "Organisation slug", "secret": False, "default": "vayux"},
        {"name": "review_window_days", "label": "Evidence freshness window (days)", "secret": False, "default": "90"},
    ]
    control_ids = [
        "dpdp.safeguards.encryption-at-rest",
        "dpdp.safeguards.access-control",
        "dpdp.safeguards.mfa-required",
        "dpdp.safeguards.audit-logging",
        "dpdp.safeguards.data-minimisation",
        "dpdp.safeguards.breach-notification-readiness",
    ]

    def controls(self, params):
        controls_path = Path(__file__).with_name("controls.yaml")
        if not controls_path.is_file():
            raise PluginFailure(
                f"controls.yaml missing at {controls_path}",
                "config",
                "the plugin directory must contain controls.yaml",
            )
        doc = safe_load_file(controls_path)
        declared = list(doc.get("controls", []))
        if not declared:
            raise PluginFailure("controls.yaml has no controls", "config")
        return declared


if __name__ == "__main__":
    raise SystemExit(DpdpSafeguards().main())