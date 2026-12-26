"use client";

import { t } from "@/i18n";
import type { EvaluationStatus } from "@/lib/openapi.types";

const STYLES: Record<EvaluationStatus, string> = {
  pass: "bg-emerald-500/10 text-emerald-800 border-emerald-500/30 ring-1 ring-emerald-500/15",
  fail: "bg-rose-500/10 text-rose-800 border-rose-500/30 ring-1 ring-rose-500/15",
  partial: "bg-amber-500/10 text-amber-800 border-amber-500/30 ring-1 ring-amber-500/15",
  unknown: "bg-slate-100 text-slate-700 border-slate-300/80 ring-1 ring-slate-200/60",
};

const DOT_STYLES: Record<EvaluationStatus, string> = {
  pass: "bg-emerald-500",
  fail: "bg-rose-500 shadow-[0_0_6px_rgba(244,63,94,0.65)]",
  partial: "bg-amber-500",
  unknown: "bg-slate-400",
};

export function StatusBadge({ status }: { status: EvaluationStatus }) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-semibold tracking-wide ${STYLES[status] || STYLES.unknown}`}
    >
      <span
        className={`h-1.5 w-1.5 rounded-full ${DOT_STYLES[status] || DOT_STYLES.unknown}`}
        aria-hidden="true"
      />
      {t(`status.${status}`)}
    </span>
  );
}
