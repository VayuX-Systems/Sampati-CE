"""Clean extension hook interface allowing external distributions to mount routers safely.

Community Edition remains self-contained AGPL-3.0 and contains zero proprietary/EE code.
"""

from __future__ import annotations

from collections.abc import Awaitable, Callable
from dataclasses import dataclass, field

from fastapi import APIRouter, FastAPI


@dataclass
class AppExtensionHooks:
    """Optional extension hooks passed to `create_app(..., hooks=...)`."""

    extra_routers: list[APIRouter] = field(default_factory=list)
    startup_callbacks: list[Callable[[FastAPI], Awaitable[None]]] = field(default_factory=list)
