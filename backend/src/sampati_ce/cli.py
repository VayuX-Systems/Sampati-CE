"""Sampati CE management CLI (`bootstrap`, `export-openapi`, `rotate-encryption-keys`, `evals`)."""

from __future__ import annotations

import asyncio
import json
import re
from pathlib import Path

import click
from sqlalchemy import func, select

from sampati_ce.ai.evals import evaluate_mapping_dataset, evaluate_pii_dataset
from sampati_ce.api.app import create_app
from sampati_ce.config import get_settings
from sampati_ce.core.audit import record_audit_event
from sampati_ce.core.crypto import CryptoService, reencrypt_all_secrets
from sampati_ce.core.plugin_loader import (
    PluginRegistry,
    reconcile_compliance_plugins,
    sync_compliance_plugins_to_db,
)
from sampati_ce.core.security import Role, hash_password
from sampati_ce.db.models import Entity, Organization, User
from sampati_ce.db.session import apply_tenant_rls_context, get_session_factory


def _slugify(value: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", value.lower()).strip("-") or "default"


@click.group()
def cli() -> None:
    """Sampati Community Edition CLI."""


@cli.command("export-openapi")
@click.option("--out", "output_path", type=click.Path(path_type=Path), default=Path("openapi.json"))
def export_openapi(output_path: Path) -> None:
    """Export FastAPI /v1 OpenAPI schema deterministically for typed frontend client generation."""
    app = create_app(skip_db_sync=True)
    schema = app.openapi()
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(json.dumps(schema, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    click.echo(f"Exported OpenAPI schema to {output_path}")


@cli.command("sync-plugins")
def sync_plugins() -> None:
    """Discover installed plugins, upsert controls/corpus, and prune uninstalled ones."""

    async def _run() -> dict[str, int]:
        registry = PluginRegistry()
        registry.discover_entry_points()
        factory = get_session_factory()
        async with factory() as session, session.begin():
            return await reconcile_compliance_plugins(session, registry, prune_removed=True)

    summary = asyncio.run(_run())
    click.echo(json.dumps(summary))


@cli.command("rotate-encryption-keys")
def rotate_encryption_keys() -> None:
    """Re-encrypt all EncryptedSecret rows under the primary Fernet key in env."""

    async def _run() -> int:
        crypto = CryptoService()
        factory = get_session_factory()
        total = 0
        async with factory() as session, session.begin():
            orgs = (await session.execute(select(Organization))).scalars().all()
            for org in orgs:
                await apply_tenant_rls_context(session, org_id=org.id)
                count = await reencrypt_all_secrets(session, crypto, org_id=org.id)
                if count > 0:
                    await record_audit_event(
                        session,
                        org_id=org.id,
                        actor="cli:rotate-encryption-keys",
                        action="security.encryption_keys.rotated",
                        target=org.id,
                        metadata={
                            "rotated_count": count,
                            "key_version": crypto.primary_key_version,
                        },
                    )
                total += count
        return total

    rotated = asyncio.run(_run())
    click.echo(f"Re-encrypted {rotated} secret(s) under primary key version.")


@cli.command("run-ai-evals")
@click.option(
    "--eval-dir",
    type=click.Path(exists=True, file_okay=False, path_type=Path),
    default=Path("evals"),
)
def run_ai_evals(eval_dir: Path) -> None:
    """Run deterministic Indian PII and control-mapping evaluation suites."""
    pii_report = evaluate_pii_dataset(eval_dir / "pii_eval_set.json")
    registry = PluginRegistry()
    registry.discover_entry_points()
    controls: list[dict[str, object]] = []
    for comp in registry.compliance_plugins.values():
        for ctrl in comp.controls:
            controls.append(ctrl.model_dump(mode="json"))
    map_report = evaluate_mapping_dataset(eval_dir / "mapping_eval_set.json", controls)
    output = {
        "pii": pii_report.__dict__,
        "mapping": map_report.__dict__,
    }
    click.echo(json.dumps(output, indent=2))
    if pii_report.f1 < 0.9 or map_report.hit_rate < 0.75:
        raise SystemExit(1)


@cli.command("bootstrap")
@click.option("--org-name", required=False, default="")
@click.option("--entity-name", required=False, default="")
@click.option("--industry", required=False, default="")
@click.option("--admin-email", required=True)
@click.option("--admin-password", required=True)
@click.option("--admin-name", required=True)
def bootstrap_cmd(
    org_name: str,
    entity_name: str,
    industry: str,
    admin_email: str,
    admin_password: str,
    admin_name: str,
) -> None:
    """Idempotently initialize single org, primary entity, admin user, and sync plugins."""

    async def _run() -> str:
        settings = get_settings()
        final_org = (org_name or settings.default_org_name).strip()
        final_entity = (entity_name or settings.default_entity_name).strip()
        final_industry = (industry or settings.default_entity_industry).strip()
        if not (final_org and final_entity and final_industry):
            raise click.ClickException(
                "Provide --org-name, --entity-name, and --industry "
                "(or set SAMPATI_DEFAULT_ORG_NAME / ENTITY_NAME / ENTITY_INDUSTRY)."
            )
        registry = PluginRegistry()
        registry.discover_entry_points()
        factory = get_session_factory()
        async with factory() as session, session.begin():
            synced = await sync_compliance_plugins_to_db(session, registry)
            existing = (await session.execute(select(func.count(Organization.id)))).scalar_one()
            if existing > 0:
                return f"Already bootstrapped. Synced {synced} controls."
            org = Organization(
                name=final_org,
                slug=_slugify(final_org),
                plan="community",
                edition="ce",
            )
            session.add(org)
            await session.flush()
            await apply_tenant_rls_context(session, org_id=org.id)
            entity = Entity(
                org_id=org.id,
                name=final_entity,
                slug=_slugify(final_entity),
                industry=final_industry,
                country="IN",
            )
            session.add(entity)
            await session.flush()
            await apply_tenant_rls_context(session, org_id=org.id, entity_id=entity.id)
            user = User(
                org_id=org.id,
                default_entity_id=entity.id,
                email=admin_email.lower(),
                full_name=admin_name,
                password_hash=hash_password(admin_password),
                role=Role.ADMIN.value,
                is_active=True,
            )
            session.add(user)
            await session.flush()
            await record_audit_event(
                session,
                org_id=org.id,
                entity_id=entity.id,
                actor=user.email,
                action="instance.bootstrapped.cli",
                target=org.id,
            )
            return f"Bootstrapped org='{org.name}', entity='{entity.name}', controls={synced}"

    click.echo(asyncio.run(_run()))
