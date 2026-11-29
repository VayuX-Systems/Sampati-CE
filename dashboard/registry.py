# SPDX-License-Identifier: AGPL-3.0
"""Plugin discovery.

Two directories, two kinds:

  plugins/platform/     aws, github, zoho-workspace   - fetch data, hold creds
  plugins/compliance/   dpdp-safeguards               - declare controls and rules

They are separate because they are separate risks.  A platform plugin is
outbound network code with a secret in it; a compliance plugin is legal text and
logic with no credentials at all.  Keeping the directories apart means a reviewer
can see immediately which kind they are looking at, and the dashboard can refuse
to give a compliance plugin an environment it has no business seeing.

Discovery is by manifest, never by import.  Nothing here executes plugin code at
load time, so a broken or hostile plugin cannot affect the dashboard until it is
deliberately run as a subprocess.
"""

from __future__ import annotations

import hashlib
from dataclasses import dataclass, field
from pathlib import Path

from . import protocol
from .db import jdumps, new_id, now
from .config import CONFIG
from .yaml import YamlError, safe_load_file

MANIFEST = "plugin.yaml"


class PluginError(ValueError):
    pass


@dataclass
class Plugin:
    kind: str
    key: str
    name: str
    directory: Path
    summary: str = ""
    version: str = "0.1.0"
    entrypoint: str = "main.py"
    protocol_version: int = 1
    framework: str = ""
    homepage: str = ""
    inputs: list = field(default_factory=list)
    sources: list = field(default_factory=list)      # platform only
    controls: list = field(default_factory=list)     # compliance only
    methods: list = field(default_factory=list)

    @property
    def path(self) -> Path:
        return self.directory / self.entrypoint

    @property
    def identity(self) -> str:
        return f"{self.kind}:{self.key}"

    def environment_name(self) -> str:
        """Env var prefix a plugin's own inputs arrive under, e.g. SAMPATI_AWS_*."""
        return "SAMPATI_" + self.key.replace("-", "_").upper()

    def input_names(self) -> list:
        return [str(i.get("name")) for i in self.inputs if i.get("name")]

    def secret_names(self) -> list:
        return [str(i.get("name")) for i in self.inputs if i.get("secret") and i.get("name")]


def _digest(path: Path) -> str:
    """Content hash so the Plugins page can show when a plugin changed."""
    digest = hashlib.sha256()
    for item in sorted(path.rglob("*")):
        if item.is_file() and "__pycache__" not in item.parts and item.suffix != ".pyc":
            digest.update(str(item.relative_to(path)).encode())
            digest.update(item.read_bytes())
    return digest.hexdigest()[:12]


def _validate(raw: dict, directory: Path, expected_kind: str) -> Plugin:
    key = raw.get("key") or directory.name
    kind = raw.get("kind")
    if kind not in protocol.PLUGIN_KINDS:
        raise PluginError(
            f"{directory.name}: kind must be 'platform' or 'compliance', got {kind!r}"
        )
    if kind != expected_kind:
        raise PluginError(
            f"{directory.name}: declared kind {kind!r} but lives in "
            f"plugins/{expected_kind}/ — the directory decides how it is run"
        )

    declared = raw.get("methods") or [
        protocol.METHOD_DESCRIBE,
        protocol.METHOD_COLLECT if kind == protocol.KIND_PLATFORM else protocol.METHOD_EVALUATE,
    ]
    entrypoint = raw.get("entrypoint") or "main.py"
    path = directory / entrypoint
    if not path.is_file():
        raise PluginError(f"{directory.name}: entrypoint {entrypoint} does not exist")

    plugin = Plugin(
        kind=kind,
        key=str(key),
        name=str(raw.get("name") or key),
        directory=directory,
        summary=str(raw.get("summary") or ""),
        version=str(raw.get("version") or "0.1.0"),
        entrypoint=entrypoint,
        protocol_version=int(raw.get("protocol") or protocol.PROTOCOL_VERSION),
        framework=str(raw.get("framework") or ""),
        homepage=str(raw.get("homepage") or ""),
        inputs=list(raw.get("inputs") or []),
        sources=[str(s) for s in (raw.get("sources") or [])],
        controls=[str(c) for c in (raw.get("controls") or [])],
        methods=[str(m) for m in declared],
    )

    if plugin.protocol_version > protocol.PROTOCOL_VERSION:
        raise PluginError(
            f"{directory.name}: needs protocol {plugin.protocol_version}, "
            f"this dashboard speaks {protocol.PROTOCOL_VERSION}"
        )
    if kind == protocol.KIND_PLATFORM and not plugin.sources:
        raise PluginError(f"{directory.name}: platform plugins must declare 'sources'")
    return plugin


def discover(directory: Path, kind: str) -> list:
    """Load every plugin manifest under a directory, sorted by key."""
    found: list[Plugin] = []
    errors: list[str] = []
    if not directory.is_dir():
        return found
    for child in sorted(directory.iterdir()):
        if not child.is_dir() or child.name.startswith((".", "_")):
            continue
        manifest = child / MANIFEST
        if not manifest.is_file():
            continue
        try:
            found.append(_validate(safe_load_file(manifest), child, kind))
        except (YamlError, PluginError, OSError, ValueError) as exc:
            errors.append(f"{child.name}: {exc}")
    if errors:
        raise PluginError("plugin manifest problems:\n  " + "\n  ".join(errors))
    return found


def discover_all() -> dict:
    """Both kinds, keyed by kind."""
    return {
        protocol.KIND_PLATFORM: discover(CONFIG.platform_dir, protocol.KIND_PLATFORM),
        protocol.KIND_COMPLIANCE: discover(CONFIG.compliance_dir, protocol.KIND_COMPLIANCE),
    }


def plugin_dir(kind: str) -> Path:
    if kind == protocol.KIND_PLATFORM:
        return CONFIG.platform_dir
    if kind == protocol.KIND_COMPLIANCE:
        return CONFIG.compliance_dir
    raise PluginError(f"unknown plugin kind {kind!r}")


def manifest_digest(plugin: Plugin) -> str:
    return _digest(plugin.directory)


def sync_plugins(conn) -> None:
    """Load plugins from disk and upsert into the registry table."""

    discovered = discover_all()
    for kind, plugins in discovered.items():
        for plugin in plugins:
            row = conn.execute("SELECT id FROM plugins WHERE kind=? AND key=?", (kind, plugin.key)).fetchone()
            if row:
                conn.execute("""UPDATE plugins SET
                    name=?, summary=?, directory=?, entrypoint=?, protocol=?,
                    version=?, framework=?, homepage=?, inputs=?, sources=?, controls=?, methods=?
                    WHERE id=?""",
                    (plugin.name, plugin.summary, str(plugin.directory), plugin.entrypoint,
                     plugin.protocol_version, plugin.version, plugin.framework,
                     plugin.homepage, jdumps(plugin.inputs), jdumps(plugin.sources),
                     jdumps(plugin.controls), jdumps(plugin.methods), row["id"]))
            else:
                pid = new_id("pl")
                conn.execute("""INSERT INTO plugins
                    (id, kind, key, name, summary, directory, entrypoint, protocol,
                     version, framework, homepage, inputs, sources, controls, methods, enabled, installed_at)
                    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)""",
                    (pid, kind, plugin.key, plugin.name, plugin.summary, str(plugin.directory),
                     plugin.entrypoint, plugin.protocol_version, plugin.version,
                     plugin.framework, plugin.homepage, jdumps(plugin.inputs),
                     jdumps(plugin.sources), jdumps(plugin.controls), jdumps(plugin.methods), 1, now()))
    conn.commit()
