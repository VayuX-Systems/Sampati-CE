"""Entry-point plugin discovery, manifest validation, and control/corpus reconciliation."""

from __future__ import annotations

import importlib
from dataclasses import dataclass, field
from importlib.metadata import entry_points
from typing import Any

from sampati_sdk import (
    COMPLIANCE_ENTRY_POINT_GROUP,
    PLATFORM_ENTRY_POINT_GROUP,
    CheckFunction,
    CompliancePlugin,
    ControlDefinition,
    PlatformPlugin,
    PluginManifest,
)
from sampati_sdk.testing import validate_manifest_dict
from sqlalchemy import delete, select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.db.models import Control, FrameworkChunk
from sampati_ce.logging import get_logger

log = get_logger(__name__)


@dataclass
class LoadedPlatformPlugin:
    manifest: PluginManifest
    plugin: PlatformPlugin


@dataclass
class LoadedCompliancePlugin:
    manifest: PluginManifest
    plugin: CompliancePlugin
    controls: list[ControlDefinition]
    check_functions: dict[str, CheckFunction] = field(default_factory=dict)


class PluginRegistry:
    """In-memory registry populated dynamically from Python entry points."""

    def __init__(self) -> None:
        self.platform_plugins: dict[str, LoadedPlatformPlugin] = {}
        self.compliance_plugins: dict[str, LoadedCompliancePlugin] = {}
        self.load_errors: list[dict[str, str]] = []

    def register_platform(self, plugin: PlatformPlugin) -> PluginManifest:
        manifest = plugin.manifest()
        _, report = validate_manifest_dict(manifest.model_dump(mode="json"))
        if not report.valid:
            raise ValueError(f"Invalid platform plugin manifest: {report.errors}")
        self.platform_plugins[manifest.id] = LoadedPlatformPlugin(manifest=manifest, plugin=plugin)
        return manifest

    def register_compliance(self, plugin: CompliancePlugin) -> PluginManifest:
        manifest = plugin.manifest()
        _, report = validate_manifest_dict(manifest.model_dump(mode="json"))
        if not report.valid:
            raise ValueError(f"Invalid compliance plugin manifest: {report.errors}")
        controls = plugin.controls()
        check_fns = plugin.check_functions()
        self.compliance_plugins[manifest.id] = LoadedCompliancePlugin(
            manifest=manifest,
            plugin=plugin,
            controls=controls,
            check_functions=check_fns,
        )
        return manifest

    def discover_entry_points(self) -> None:
        """Reload all installed platform and compliance plugins via entry points."""
        importlib.invalidate_caches()
        self.platform_plugins.clear()
        self.compliance_plugins.clear()
        self.load_errors.clear()

        for ep in entry_points(group=PLATFORM_ENTRY_POINT_GROUP):
            try:
                factory = ep.load()
                instance = factory()
                if not isinstance(instance, PlatformPlugin):
                    raise TypeError(f"{ep.name} did not return a PlatformPlugin")
                manifest = self.register_platform(instance)
                log.info("platform_plugin_loaded", plugin_id=manifest.id, version=manifest.version)
            except Exception as exc:
                log.error("platform_plugin_load_failed", entry_point=ep.name, error=str(exc))
                self.load_errors.append(
                    {"group": PLATFORM_ENTRY_POINT_GROUP, "name": ep.name, "error": str(exc)}
                )

        for ep in entry_points(group=COMPLIANCE_ENTRY_POINT_GROUP):
            try:
                factory = ep.load()
                instance = factory()
                if not isinstance(instance, CompliancePlugin):
                    raise TypeError(f"{ep.name} did not return a CompliancePlugin")
                manifest = self.register_compliance(instance)
                log.info(
                    "compliance_plugin_loaded",
                    plugin_id=manifest.id,
                    framework=manifest.framework,
                    version=manifest.version,
                )
            except Exception as exc:
                log.error("compliance_plugin_load_failed", entry_point=ep.name, error=str(exc))
                self.load_errors.append(
                    {"group": COMPLIANCE_ENTRY_POINT_GROUP, "name": ep.name, "error": str(exc)}
                )

    def get_platform(self, plugin_id: str) -> LoadedPlatformPlugin | None:
        return self.platform_plugins.get(plugin_id)

    def get_compliance_for_framework(self, framework: str) -> LoadedCompliancePlugin | None:
        for loaded in self.compliance_plugins.values():
            if loaded.manifest.framework == framework:
                return loaded
        return None

    def catalog(self) -> list[dict[str, Any]]:
        items: list[dict[str, Any]] = []
        for plat in sorted(self.platform_plugins.values(), key=lambda x: x.manifest.id):
            items.append(plat.manifest.model_dump(mode="json"))
        for comp in sorted(self.compliance_plugins.values(), key=lambda x: x.manifest.id):
            items.append(comp.manifest.model_dump(mode="json"))
        return items


async def reconcile_compliance_plugins(
    session: AsyncSession,
    registry: PluginRegistry,
    *,
    prune_removed: bool = True,
) -> dict[str, int]:
    """Upsert active compliance plugin controls/corpus and prune uninstalled ones.

    Historical findings, finding_history, immutable evidence, and audit_events are preserved.
    """
    synced_controls = 0
    active_control_keys: set[tuple[str, str, str]] = set()
    active_frameworks: set[str] = set()

    for loaded in registry.compliance_plugins.values():
        manifest = loaded.manifest
        if manifest.framework:
            active_frameworks.add(manifest.framework)
        for ctrl in loaded.controls:
            active_control_keys.add((ctrl.framework, ctrl.framework_version, ctrl.control_id))
            stmt = select(Control).where(
                Control.framework == ctrl.framework,
                Control.framework_version == ctrl.framework_version,
                Control.control_id == ctrl.control_id,
            )
            existing = (await session.execute(stmt)).scalar_one_or_none()
            data = {
                "plugin_id": manifest.id,
                "control_id": ctrl.control_id,
                "framework": ctrl.framework,
                "framework_version": ctrl.framework_version,
                "title": ctrl.title,
                "description": ctrl.description,
                "category": ctrl.category,
                "severity": ctrl.severity.value,
                "requires": list(ctrl.requires),
                "max_evidence_age_hours": ctrl.max_evidence_age_hours,
                "rule": ctrl.rule.model_dump(mode="json"),
                "manual_evidence": (
                    ctrl.manual_evidence.model_dump(mode="json") if ctrl.manual_evidence else None
                ),
                "citations": [c.model_dump(mode="json") for c in ctrl.citations],
                "remediation": ctrl.remediation,
                "owner_role_hint": ctrl.owner_role_hint,
            }
            if existing is None:
                session.add(Control(**data))
            else:
                for k, v in data.items():
                    setattr(existing, k, v)
            synced_controls += 1

        if manifest.framework:
            await session.execute(
                delete(FrameworkChunk).where(FrameworkChunk.framework == manifest.framework)
            )
            for chunk in loaded.plugin.law_corpus():
                session.add(
                    FrameworkChunk(
                        framework=manifest.framework,
                        source=chunk.get("source", manifest.name),
                        clause=chunk.get("clause", "General"),
                        text=chunk.get("text", ""),
                    )
                )

    pruned_controls = 0
    pruned_chunks = 0
    if prune_removed:
        existing_controls = (await session.execute(select(Control))).scalars().all()
        for row in existing_controls:
            key = (row.framework, row.framework_version, row.control_id)
            if key not in active_control_keys:
                await session.delete(row)
                pruned_controls += 1

        existing_chunks = (await session.execute(select(FrameworkChunk))).scalars().all()
        for chunk_row in existing_chunks:
            if chunk_row.framework not in active_frameworks:
                await session.delete(chunk_row)
                pruned_chunks += 1

    await session.flush()
    return {
        "synced_controls": synced_controls,
        "pruned_controls": pruned_controls,
        "pruned_chunks": pruned_chunks,
    }


async def sync_compliance_plugins_to_db(session: AsyncSession, registry: PluginRegistry) -> int:
    """Backward-compatible wrapper returning count of synced controls."""
    summary = await reconcile_compliance_plugins(session, registry, prune_removed=True)
    return summary["synced_controls"]
