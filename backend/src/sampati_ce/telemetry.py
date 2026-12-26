"""Lightweight OpenTelemetry-compatible metrics registry for Beta observability."""

from __future__ import annotations

import threading
from collections import defaultdict


class MetricsRegistry:
    """Thread-safe in-memory counters exported in Prometheus/OpenMetrics text format."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._counters: dict[tuple[str, tuple[tuple[str, str], ...]], float] = defaultdict(float)

    def inc(self, name: str, value: float = 1.0, **labels: str) -> None:
        key = (name, tuple(sorted(labels.items())))
        with self._lock:
            self._counters[key] += value

    def render_prometheus(self) -> str:
        lines: list[str] = []
        with self._lock:
            items = sorted(self._counters.items())
        seen_names: set[str] = set()
        for (name, labels), val in items:
            if name not in seen_names:
                lines.append(f"# TYPE {name} counter")
                seen_names.add(name)
            if labels:
                rendered_labels = ",".join(f'{k}="{v}"' for k, v in labels)
                lines.append(f"{name}{{{rendered_labels}}} {val}")
            else:
                lines.append(f"{name} {val}")
        if not lines:
            lines.append("# No metrics recorded yet")
        return "\n".join(lines) + "\n"


metrics = MetricsRegistry()
