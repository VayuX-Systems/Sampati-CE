"""Runtime DB-backed BYOK AI configuration resolver (falls back to env vars)."""

from __future__ import annotations

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.ai.providers import (
    AnthropicProvider,
    LLMProvider,
    OllamaProvider,
    OpenAICompatibleProvider,
    build_llm_provider,
)
from sampati_ce.config import get_settings
from sampati_ce.core.crypto import CryptoService
from sampati_ce.db.models import AIProviderConfig, EncryptedSecret


async def resolve_org_llm_provider(
    session: AsyncSession,
    crypto: CryptoService,
    *,
    org_id: str,
    entity_id: str,
) -> tuple[LLMProvider | None, dict[str, object]]:
    """Resolve active LLM provider from org DB config (encrypted key) or env defaults."""
    settings = get_settings()
    row = (
        await session.execute(select(AIProviderConfig).where(AIProviderConfig.org_id == org_id))
    ).scalar_one_or_none()

    if row is None:
        env_provider = build_llm_provider(settings)
        return env_provider, {
            "source": "env",
            "provider": env_provider.provider_name if env_provider else settings.ai_provider,
            "model": env_provider.model_name if env_provider else settings.ai_model,
            "base_url": settings.ai_base_url,
            "has_api_key": bool(settings.ai_api_key),
            "enabled": env_provider is not None,
        }

    meta = {
        "source": "database",
        "provider": row.provider,
        "model": row.model,
        "base_url": row.base_url,
        "has_api_key": row.api_key_secret_id is not None,
        "enabled": row.enabled,
    }
    if not row.enabled or row.provider == "none":
        return None, meta

    api_key = ""
    if row.api_key_secret_id:
        sec = (
            await session.execute(
                select(EncryptedSecret).where(
                    EncryptedSecret.id == row.api_key_secret_id,
                    EncryptedSecret.org_id == org_id,
                    EncryptedSecret.entity_id == entity_id,
                )
            )
        ).scalar_one_or_none()
        if sec is not None:
            api_key = crypto.decrypt(sec.ciphertext)

    if row.provider == "openai":
        if not api_key:
            return None, meta
        return (
            OpenAICompatibleProvider(
                api_key=api_key,
                model=row.model,
                base_url=row.base_url,
                timeout=settings.ai_timeout_seconds,
            ),
            meta,
        )
    if row.provider == "anthropic":
        if not api_key:
            return None, meta
        return (
            AnthropicProvider(
                api_key=api_key,
                model=row.model,
                base_url=row.base_url,
                timeout=settings.ai_timeout_seconds,
            ),
            meta,
        )
    if row.provider == "ollama":
        return (
            OllamaProvider(
                model=row.model,
                base_url=row.base_url,
                timeout=settings.ai_timeout_seconds,
            ),
            meta,
        )
    return None, meta
