"use client";

import { t } from "@/i18n";
import type { EvaluationStatus } from "@/lib/openapi.types";

const STYLES: Record<EvaluationStatus, string> = {
  pass: "bg-emerald-50 text-emerald-800 border-emerald-200",
  fail: "bg-red-50 text-red-800 border-red-200",
  partial: "bg-amber-50 text-amber-800 border-amber-200",
  unknown: "bg-slate-100 text-slate-700 border-slate-300",
};

const DOT_STYLES: Record<EvaluationStatus, string> = {
  pass: "bg-emerald-500",
  fail: "bg-red-500",
  partial: "bg-amber-500",
  unknown: "bg-slate-400",
};

export function StatusBadge({ status }: { status: EvaluationStatus }) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-semibold ${STYLES[status] || STYLES.unknown}`}
    >
      <span className={`h-1.5 w-1.5 rounded-full ${DOT_STYLES[status] || DOT_STYLES.unknown}`} aria-hidden="true" />
      {t(`status.${status}`)}
    </span>
  );
}
