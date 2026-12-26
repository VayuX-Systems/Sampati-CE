"use client";

import type { Severity } from "@/lib/openapi.types";

const STYLES: Record<Severity, string> = {
  critical: "bg-rose-950 text-rose-100 border-rose-800 shadow-sm",
  high: "bg-saffron-100 text-saffron-700 border-saffron-300",
  medium: "bg-navy-50 text-navy-700 border-navy-200",
  low: "bg-slate-100 text-slate-600 border-slate-200",
};

export function SeverityBadge({ severity }: { severity: Severity }) {
  return (
    <span
      className={`inline-flex items-center rounded-md border px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider ${STYLES[severity] || STYLES.medium}`}
    >
      {severity}
    </span>
  );
}
