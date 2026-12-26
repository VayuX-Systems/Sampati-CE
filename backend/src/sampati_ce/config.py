"""Environment-driven application configuration with production safety checks."""

from __future__ import annotations

import secrets
from functools import lru_cache
from typing import Literal

from cryptography.fernet import Fernet
from pydantic import Field, model_validator
from pydantic_settings import BaseSettings, SettingsConfigDict

# Process-local ephemeral dev fallback keys so dev/test never ship hardcoded static secrets.
_EPHEMERAL_FERNET_KEY = Fernet.generate_key().decode("ascii")
_EPHEMERAL_JWT_SECRET = secrets.token_urlsafe(48)


class Settings(BaseSettings):
    """Runtime settings read from environment variables (`SAMPATI_*`)."""

    model_config = SettingsConfigDict(
        env_prefix="SAMPATI_",
        env_file=".env",
        env_file_encoding="utf-8",
        extra="ignore",
    )

    env: Literal["development", "test", "staging", "production"] = "development"
    log_level: str = "INFO"

    database_url: str = "postgresql+asyncpg://sampati:sampati@localhost:5432/sampati"
    redis_url: str = "redis://localhost:6379/0"

    # Comma-separated Fernet keys (first encrypts; all decrypt during key rotation)
    encryption_keys: str = ""
    jwt_secret: str = ""
    jwt_algorithm: str = "HS256"
    jwt_expire_minutes: int = Field(default=480, ge=5, le=10080)
    auth_cookie_name: str = "sampati_session"
    auth_cookie_secure: bool | None = None

    cors_origins: str = "http://localhost:3000"

    default_org_name: str = ""
    default_entity_name: str = ""
    default_entity_industry: str = ""
    default_schedule_cron: str = "0 */6 * * *"

    # Optional BYOK AI configuration (assistive only; never decides pass/fail)
    ai_provider: Literal["none", "openai", "anthropic", "ollama"] = "none"
    ai_model: str = ""
    ai_api_key: str = ""
    ai_base_url: str = ""
    ai_timeout_seconds: float = Field(default=30.0, ge=1.0, le=120.0)

    # Local evidence blob storage & security hardening
    storage_dir: str = "./.sampati_storage"
    max_upload_bytes: int = Field(default=10_485_760, ge=1024, le=104_857_600)
    login_rate_limit_max: int = Field(default=10, ge=1, le=1000)
    login_rate_limit_window_seconds: int = Field(default=60, ge=1, le=3600)
    enforce_csrf_origin: bool = True

    # Set false only in local/unit tests when Redis is unavailable
    queue_enabled: bool = True

    @model_validator(mode="after")
    def _enforce_security_defaults(self) -> Settings:
        is_prod = self.env in ("production", "staging")
        if not self.encryption_keys.strip():
            if is_prod:
                raise ValueError(
                    "SAMPATI_ENCRYPTION_KEYS must be set explicitly in staging/production"
                )
            self.encryption_keys = _EPHEMERAL_FERNET_KEY
        if not self.jwt_secret.strip():
            if is_prod:
                raise ValueError("SAMPATI_JWT_SECRET must be set explicitly in staging/production")
            self.jwt_secret = _EPHEMERAL_JWT_SECRET
        if is_prod and len(self.jwt_secret.strip()) < 32:
            raise ValueError("SAMPATI_JWT_SECRET must be at least 32 characters")
        if self.auth_cookie_secure is None:
            self.auth_cookie_secure = is_prod
        return self

    @property
    def encryption_key_list(self) -> list[str]:
        return [k.strip() for k in self.encryption_keys.split(",") if k.strip()]

    @property
    def cors_origin_list(self) -> list[str]:
        return [o.strip() for o in self.cors_origins.split(",") if o.strip()]


@lru_cache(maxsize=1)
def get_settings() -> Settings:
    """Cached singleton settings instance."""
    return Settings()
