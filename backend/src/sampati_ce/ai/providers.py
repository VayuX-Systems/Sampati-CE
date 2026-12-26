"""Provider-agnostic BYOK LLM adapter (OpenAI-compatible, Anthropic, local Ollama, none)."""

from __future__ import annotations

from abc import ABC, abstractmethod
from dataclasses import dataclass

import httpx

from sampati_ce.config import Settings, get_settings


@dataclass(frozen=True)
class LLMResponse:
    content: str
    provider: str
    model: str


class LLMProvider(ABC):
    provider_name: str
    model_name: str

    @abstractmethod
    async def generate(self, system_prompt: str, user_prompt: str) -> LLMResponse:
        """Produce an assistive text response. Caller guarantees PII is redacted."""


class OpenAICompatibleProvider(LLMProvider):
    """Works with OpenAI, Azure/vLLM, Together, or any OpenAI-compatible endpoint."""

    def __init__(self, *, api_key: str, model: str, base_url: str, timeout: float) -> None:
        self.provider_name = "openai"
        self.model_name = model or "gpt-4o-mini"
        self._api_key = api_key
        self._base_url = (base_url or "https://api.openai.com/v1").rstrip("/")
        self._timeout = timeout

    async def generate(self, system_prompt: str, user_prompt: str) -> LLMResponse:
        async with httpx.AsyncClient(timeout=self._timeout) as client:
            resp = await client.post(
                f"{self._base_url}/chat/completions",
                headers={"Authorization": f"Bearer {self._api_key}"},
                json={
                    "model": self.model_name,
                    "temperature": 0.1,
                    "messages": [
                        {"role": "system", "content": system_prompt},
                        {"role": "user", "content": user_prompt},
                    ],
                },
            )
            resp.raise_for_status()
            data = resp.json()
            text = data["choices"][0]["message"]["content"]
            return LLMResponse(content=text, provider=self.provider_name, model=self.model_name)


class AnthropicProvider(LLMProvider):
    def __init__(self, *, api_key: str, model: str, base_url: str, timeout: float) -> None:
        self.provider_name = "anthropic"
        self.model_name = model or "claude-3-5-sonnet-latest"
        self._api_key = api_key
        self._base_url = (base_url or "https://api.anthropic.com").rstrip("/")
        self._timeout = timeout

    async def generate(self, system_prompt: str, user_prompt: str) -> LLMResponse:
        async with httpx.AsyncClient(timeout=self._timeout) as client:
            resp = await client.post(
                f"{self._base_url}/v1/messages",
                headers={
                    "x-api-key": self._api_key,
                    "anthropic-version": "2023-06-01",
                },
                json={
                    "model": self.model_name,
                    "max_tokens": 1024,
                    "system": system_prompt,
                    "messages": [{"role": "user", "content": user_prompt}],
                },
            )
            resp.raise_for_status()
            data = resp.json()
            text = data["content"][0]["text"]
            return LLMResponse(content=text, provider=self.provider_name, model=self.model_name)


class OllamaProvider(LLMProvider):
    """Local zero-egress inference via Ollama."""

    def __init__(self, *, model: str, base_url: str, timeout: float) -> None:
        self.provider_name = "ollama"
        self.model_name = model or "llama3.2"
        self._base_url = (base_url or "http://localhost:11434").rstrip("/")
        self._timeout = timeout

    async def generate(self, system_prompt: str, user_prompt: str) -> LLMResponse:
        async with httpx.AsyncClient(timeout=self._timeout) as client:
            resp = await client.post(
                f"{self._base_url}/api/chat",
                json={
                    "model": self.model_name,
                    "stream": False,
                    "messages": [
                        {"role": "system", "content": system_prompt},
                        {"role": "user", "content": user_prompt},
                    ],
                },
            )
            resp.raise_for_status()
            data = resp.json()
            text = data["message"]["content"]
            return LLMResponse(content=text, provider=self.provider_name, model=self.model_name)


def build_llm_provider(settings: Settings | None = None) -> LLMProvider | None:
    """Instantiate configured BYOK provider, or None when AI provider is unconfigured."""
    cfg = settings or get_settings()
    if cfg.ai_provider == "none":
        return None
    if cfg.ai_provider == "openai":
        if not cfg.ai_api_key:
            return None
        return OpenAICompatibleProvider(
            api_key=cfg.ai_api_key,
            model=cfg.ai_model,
            base_url=cfg.ai_base_url,
            timeout=cfg.ai_timeout_seconds,
        )
    if cfg.ai_provider == "anthropic":
        if not cfg.ai_api_key:
            return None
        return AnthropicProvider(
            api_key=cfg.ai_api_key,
            model=cfg.ai_model,
            base_url=cfg.ai_base_url,
            timeout=cfg.ai_timeout_seconds,
        )
    if cfg.ai_provider == "ollama":
        return OllamaProvider(
            model=cfg.ai_model,
            base_url=cfg.ai_base_url,
            timeout=cfg.ai_timeout_seconds,
        )
    return None
