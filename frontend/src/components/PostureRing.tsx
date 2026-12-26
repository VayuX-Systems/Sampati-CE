"use client";

export function PostureRing({ score, label }: { score: number; label: string }) {
  const clamped = Math.max(0, Math.min(100, score));
  const radius = 52;
  const circumference = 2 * Math.PI * radius;
  const strokeDashoffset = circumference - (clamped / 100) * circumference;
  const strokeColor = clamped >= 80 ? "#10B981" : clamped >= 50 ? "#F2A33A" : "#DC2626";

  return (
    <div className="flex items-center gap-5" role="img" aria-label={`${label}: ${clamped.toFixed(1)}%`}>
      <div className="relative h-32 w-32 shrink-0">
        <svg viewBox="0 0 128 128" className="h-32 w-32 -rotate-90">
          <circle cx="64" cy="64" r={radius} fill="none" stroke="#E2E8F0" strokeWidth="12" />
          <circle
            cx="64"
            cy="64"
            r={radius}
            fill="none"
            stroke={strokeColor}
            strokeWidth="12"
            strokeLinecap="round"
            strokeDasharray={circumference}
            strokeDashoffset={strokeDashoffset}
          />
        </svg>
        <div className="absolute inset-0 flex flex-col items-center justify-center">
          <span className="text-2xl font-bold text-navy-700">{clamped.toFixed(0)}%</span>
          <span className="text-[11px] font-medium uppercase tracking-wide text-slate-500">pass</span>
        </div>
      </div>
      <div>
        <p className="text-sm font-medium text-slate-500">{label}</p>
        <p className="mt-1 text-xs text-slate-500">
          Computed deterministically as share of controls with all findings passing.
        </p>
      </div>
    </div>
  );
}
