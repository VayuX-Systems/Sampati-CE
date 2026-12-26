"use client";

import React, { useState } from "react";
import { Check, Copy } from "lucide-react";

export function CopyChip({
  value,
  display,
  prefix,
  className = "",
}: {
  value: string;
  display?: string;
  prefix?: string;
  className?: string;
}) {
  const [copied, setCopied] = useState(false);

  const handleCopy = async (e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard API unavailable in restricted contexts
    }
  };

  return (
    <button
      type="button"
      onClick={handleCopy}
      title={`Copy ${value}`}
      className={`inline-flex items-center gap-1.5 rounded-md border border-slate-200/90 bg-slate-50 px-2 py-0.5 font-mono text-[11px] font-medium text-slate-700 transition hover:border-navy-300 hover:bg-navy-50 hover:text-navy-800 ${className}`}
    >
      {prefix && <span className="text-slate-400">{prefix}</span>}
      <span className="tabular-nums">{display || value}</span>
      {copied ? (
        <Check className="h-3 w-3 text-emerald-600" aria-hidden="true" />
      ) : (
        <Copy className="h-3 w-3 text-slate-400" aria-hidden="true" />
      )}
    </button>
  );
}
