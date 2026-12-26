"use client";

import type { Severity } from "@/lib/openapi.types";

const STYLES: Record<Severity, string> = {
  critical: "bg-red-100 text-red-900 border-red-200",
  high: "bg-saffron-100 text-saffron-700 border-saffron-300",
  medium: "bg-navy-50 text-navy-700 border-navy-200",
  low: "bg-slate-100 text-slate-700 border-slate-200",
};

export function SeverityBadge({ severity }: { severity: Severity }) {
  return (
    <span
      className={`inline-flex items-center rounded border px-2 py-0.5 text-xs font-medium uppercase tracking-wide ${STYLES[severity] || STYLES.medium}`}
    >
      {severity}
    </span>
  );
}
