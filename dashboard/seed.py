# SPDX-License-Identifier: AGPL-3.0
"""Deprecated. Demo seeding has been removed; collection is live-only.

This module is kept only as a no-op stub so older references keep importing.
"""

from __future__ import annotations


def seed_demo(conn) -> dict:
    """No longer seeds demo data. Kept for import compatibility."""
    return {"batches": 0, "records": 0, "error": "demo seeding removed; collect live evidence instead"}
