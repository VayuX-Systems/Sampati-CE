"use client";

import { ShieldAlert, ShieldCheck } from "lucide-react";

export function PostureRing({
  score,
  label,
  passingControls,
  totalControls,
}: {
  score: number;
  label: string;
  passingControls?: number;
  totalControls?: number;
}) {
  const clamped = Math.max(0, Math.min(100, score));
  const radius = 52;
  const circumference = 2 * Math.PI * radius;
  const strokeDashoffset = circumference - (clamped / 100) * circumference;

  const isHealthy = clamped >= 80;
  const isWarning = clamped >= 50 && clamped < 80;
  const gradStart = isHealthy ? "#10B981" : isWarning ? "#C8102E" : "#F43F5E";
  const gradEnd = isHealthy ? "#059669" : isWarning ? "#D97706" : "#E11D48";
  const badgeStyle = isHealthy
    ? "bg-emerald-50 text-emerald-700 border-emerald-200"
    : isWarning
      ? "bg-saffron-50 text-saffron-700 border-saffron-200"
      : "bg-rose-50 text-rose-700 border-rose-200";
  const badgeText = isHealthy
    ? "Strong Posture"
    : isWarning
      ? "Moderate Risk"
      : totalControls === 0
        ? "Awaiting Controls"
        : "Attention Required";

  return (
    <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:gap-5">
      <div
        className="relative h-32 w-32 shrink-0 self-center sm:self-auto"
        role="img"
        aria-label={`${label}: ${clamped.toFixed(1)}%`}
      >
        <svg
          viewBox="0 0 128 128"
          className="h-32 w-32 -rotate-90 drop-shadow-sm"
          aria-hidden="true"
        >
          <defs>
            <linearGradient id="posture-ring-grad" x1="0%" y1="0%" x2="100%" y2="100%">
              <stop offset="0%" stopColor={gradStart} />
              <stop offset="100%" stopColor={gradEnd} />
            </linearGradient>
          </defs>
          <circle
            cx="64"
            cy="64"
            r={radius}
            fill="none"
            stroke="#E8EEF6"
            strokeWidth="11"
          />
          <circle
            cx="64"
            cy="64"
            r={radius}
            fill="none"
            stroke="url(#posture-ring-grad)"
            strokeWidth="11"
            strokeLinecap="round"
            strokeDasharray={circumference}
            strokeDashoffset={strokeDashoffset}
            className="transition-all duration-700 ease-out"
          />
        </svg>
        <div className="absolute inset-0 flex flex-col items-center justify-center" aria-hidden="true">
          <span className="tabular-nums text-2xl font-extrabold tracking-tight text-navy-900">
            {clamped.toFixed(0)}%
          </span>
          <span className="text-[10px] font-bold uppercase tracking-widest text-slate-600">
            pass
          </span>
        </div>
      </div>

      <div className="min-w-0 flex-1 space-y-2">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm font-bold text-navy-900">{label}</span>
          <span
            className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider ${badgeStyle}`}
          >
            {isHealthy ? (
              <ShieldCheck className="h-3 w-3" aria-hidden="true" />
            ) : (
              <ShieldAlert className="h-3 w-3" aria-hidden="true" />
            )}
            {badgeText}
          </span>
        </div>

        <p className="text-xs leading-relaxed text-slate-600">
          Computed deterministically as share of controls with all checks passing.
        </p>

        {typeof passingControls === "number" && typeof totalControls === "number" && (
          <div className="inline-flex items-center gap-1.5 whitespace-nowrap rounded-lg bg-navy-50 px-2.5 py-1 text-xs font-semibold text-navy-800">
            <span className="tabular-nums font-bold">{passingControls}</span>
            <span className="text-slate-500">of</span>
            <span className="tabular-nums font-bold">{totalControls}</span>
            <span className="text-slate-600">controls passing</span>
          </div>
        )}
      </div>
    </div>
  );
}
