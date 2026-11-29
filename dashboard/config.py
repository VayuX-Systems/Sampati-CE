# SPDX-License-Identifier: AGPL-3.0
from __future__ import annotations

import os
import re
import sqlite3
from pathlib import Path

# dotenv loading (this code can appear before from __future__ imports)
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
DATA_DIR = Path(os.environ.get("SAMPATI_DATA_DIR") or (REPO_ROOT / ".sampati"))
_env_path = REPO_ROOT / ".env"
_load_env_file(_env_path)

"""Configuration, read from environment with sane local defaults.

Nothing here needs a .env file to run the prototype; `sampati dev` works with no
configuration at all.  Values are overridable because the same code has to run
on a managed host later.
"""

def _int(name: str, default: int) -> int:
    try:
        return int(os.environ.get(name, "") or default)
    except ValueError:
        return default


def _bool(name: str, default: bool) -> bool:
    raw = os.environ.get(name)
    if raw is None:
        return default
    return raw.strip().lower() in {"1", "true", "yes", "on"}


class Config:
    def __init__(self) -> None:
        self.env = os.environ.get("SAMPATI_ENV", "dev")
        self.host = os.environ.get("SAMPATI_HOST", "127.0.0.1")
        self.port = _int("SAMPATI_PORT", 8000)
        self.base_url = os.environ.get("SAMPATI_BASE_URL", f"http://{self.host}:{self.port}")

        self.data_dir = DATA_DIR
        self.db_path = Path(os.environ.get("SAMPATI_DB") or (self.data_dir / "sampati.db"))

        # Two plugin directories, because the kinds do different jobs and are
        # reviewed by different people: platform plugins hold credentials and
        # reach outward; compliance plugins are legal text plus logic.
        self.platform_dir = Path(
            os.environ.get("SAMPATI_PLATFORM_PLUGINS") or (REPO_ROOT / "plugins" / "platform")
        )
        self.compliance_dir = Path(
            os.environ.get("SAMPATI_COMPLIANCE_PLUGINS") or (REPO_ROOT / "plugins" / "compliance")
        )

        # Plugin process limits.
        self.collect_timeout = _int("SAMPATI_COLLECT_TIMEOUT", 60)
        self.evaluate_timeout = _int("SAMPATI_EVALUATE_TIMEOUT", 30)
        self.max_output_bytes = _int("SAMPATI_PLUGIN_MAX_OUTPUT", 8_000_000)

        # Prototype credential handling.  Real encryption arrives with the
        # funded build; until then secrets are never stored in the database and
        # never printed anywhere.
        self.key_mode = os.environ.get("SAMPATI_KEY_MODE", "env")

        # Allow the dashboard to shell out to plugins.  Set false to make the
        # UI read-only against already-collected evidence.
        self.plugins_enabled = _bool("SAMPATI_PLUGINS_ENABLED", True)

        # Where to find sampati_sdk for plugin children.  The SDK is a separate
        # MIT-licensed artifact, so it is added to the child's PYTHONPATH rather
        # than vendored into this repository.  Override with SAMPATI_SDK_PATH
        # once the SDK is installed properly or published to PyPI.
        self.sdk_path = Path(
            os.environ.get("SAMPATI_SDK_PATH") or (REPO_ROOT / "sampati-sdk" / "src")
        )

        # Live collection is the only mode; plugins fetch from real platforms.
        self.live = True

    def ensure_dirs(self) -> None:
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self.data_dir.chmod(0o700)


CONFIG = Config()