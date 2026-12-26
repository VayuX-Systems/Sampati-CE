"use client";

import React, { useEffect, useState } from "react";
import { BookOpenCheck, ChevronDown, Sparkles } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { SeverityBadge } from "@/components/SeverityBadge";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import type { Control, MappingSuggestionResponse } from "@/lib/openapi.types";

export default function ControlsPage() {
  const [controls, setControls] = useState<Control[]>([]);
  const [frameworkFilter, setFrameworkFilter] = useState("");
  const [policyText, setPolicyText] = useState("");
  const [suggestions, setSuggestions] = useState<MappingSuggestionResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .listControls()
      .then(setControls)
      .catch((err) => setError(err instanceof Error ? err.message : "Failed to load controls"))
      .finally(() => setLoading(false));
  }, []);

  const frameworks = Array.from(new Set(controls.map((c) => c.framework))).sort();
  const visible = frameworkFilter ? controls.filter((c) => c.framework === frameworkFilter) : controls;

  const handleSuggest = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!policyText.trim()) return;
    setBusy(true);
    setError(null);
    try {
      setSuggestions(await api.suggestMappings(policyText.trim(), frameworkFilter || undefined));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Mapping suggestion failed");
    } finally {
      setBusy(false);
    }
  };

  return (
    <AppShell>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-2xl font-extrabold tracking-tight text-navy-900">
              {t("controls.title")}
            </h1>
            <span className="tabular-nums rounded-full bg-navy-100 px-2.5 py-0.5 text-xs font-bold text-navy-800">
              {visible.length}
            </span>
          </div>
          <p className="mt-1 text-sm text-slate-600">{t("controls.subtitle")}</p>
        </div>
        <select
          aria-label="Filter controls by framework"
          value={frameworkFilter}
          onChange={(e) => setFrameworkFilter(e.target.value)}
          className="rounded-xl border border-slate-300 bg-white px-3.5 py-2 text-sm font-medium text-navy-800 shadow-2xs"
        >
          <option value="">All frameworks</option>
          {frameworks.map((fw) => (
            <option key={fw} value={fw}>
              {fw}
            </option>
          ))}
        </select>
      </div>

      {error && (
        <div role="alert" className="mt-4 rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800">
          {error}
        </div>
      )}

      <section className="mt-6 rounded-2xl border border-saffron-200/90 bg-gradient-to-br from-saffron-50/80 via-white to-white p-5 shadow-card">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-sm font-bold text-saffron-700">
            <Sparkles className="h-4 w-4" aria-hidden="true" />
            <h2>{t("controls.assistantHeading")}</h2>
          </div>
          <span className="rounded-full border border-saffron-200 bg-saffron-50 px-2.5 py-0.5 text-[10px] font-bold uppercase tracking-wider text-saffron-700">
            Indian PII Auto-Redacted
          </span>
        </div>
        <p className="mt-1 text-xs text-saffron-700/90">{t("controls.confirmWarning")}</p>

        <form onSubmit={handleSuggest} className="mt-3 space-y-3">
          <textarea
            rows={3}
            required
            value={policyText}
            onChange={(e) => setPolicyText(e.target.value)}
            placeholder={t("controls.assistantPlaceholder")}
            className="w-full rounded-xl border border-saffron-200 bg-white px-3.5 py-2.5 text-sm text-navy-900 shadow-2xs transition focus:border-navy-500"
          />
          <button
            type="submit"
            disabled={busy}
            className="inline-flex items-center gap-2 rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white shadow-sm transition hover:bg-navy-700 disabled:opacity-60"
          >
            <Sparkles className="h-3.5 w-3.5 text-saffron-300" aria-hidden="true" />
            {busy ? "Analyzing..." : t("controls.suggestButton")}
          </button>
        </form>

        {suggestions && (
          <div className="mt-4 space-y-3 rounded-xl border border-saffron-200 bg-white p-4 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2 font-semibold text-navy-800">
              <span>Mode: {suggestions.mode}</span>
              <span className="font-mono text-[11px] text-slate-600">
                Redacted PII: {JSON.stringify(suggestions.pii_redacted_counts)}
              </span>
            </div>
            <p className="leading-relaxed text-slate-600">{suggestions.note}</p>
            {suggestions.suggestions.length === 0 ? (
              <p className="text-slate-500">No candidate controls matched that excerpt.</p>
            ) : (
              <ul className="divide-y divide-slate-100">
                {suggestions.suggestions.map((s) => (
                  <li key={`${s.framework}-${s.control_id}`} className="flex flex-wrap items-center justify-between gap-2 py-2.5">
                    <div>
                      <span className="rounded bg-navy-50 px-1.5 py-0.5 font-mono font-bold text-navy-700">
                        {s.control_id}
                      </span>{" "}
                      <span className="font-semibold text-navy-900">{s.title}</span>{" "}
                      <span className="text-slate-500">({s.framework})</span>
                    </div>
                    <span className="tabular-nums rounded-full bg-emerald-50 px-2 py-0.5 font-mono text-[11px] font-bold text-emerald-700">
                      score {s.score}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </section>

      <div className="mt-6 space-y-3">
        {loading ? (
          Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="h-14 animate-pulse rounded-2xl bg-white" />
          ))
        ) : visible.length === 0 ? (
          <div className="flex flex-col items-center rounded-2xl border border-dashed border-slate-300 bg-white p-10 text-center shadow-card">
            <BookOpenCheck className="h-8 w-8 text-slate-400" aria-hidden="true" />
            <p className="mt-2 text-sm font-medium text-slate-500">No compliance controls synced yet.</p>
          </div>
        ) : (
          visible.map((c) => (
            <details
              key={c.id}
              className="group overflow-hidden rounded-2xl border border-slate-200/80 bg-white shadow-card transition hover:border-navy-200"
            >
              <summary className="flex cursor-pointer flex-wrap items-center justify-between gap-2 px-5 py-3.5 text-sm">
                <div className="flex flex-wrap items-center gap-2.5">
                  <span className="rounded bg-navy-50 px-2 py-0.5 font-mono text-xs font-bold text-navy-700">
                    {c.control_id}
                  </span>
                  <span className="font-bold text-navy-900">{c.title}</span>
                  <SeverityBadge severity={c.severity} />
                </div>
                <div className="flex items-center gap-2.5 text-xs text-slate-500">
                  <span className="rounded-md border border-navy-200/60 bg-navy-50/70 px-2 py-0.5 font-mono text-[11px] font-semibold text-navy-700">
                    {String(c.rule.engine || "yaml")}
                  </span>
                  <span className="font-medium">
                    {c.framework} v{c.framework_version}
                  </span>
                  <ChevronDown className="h-4 w-4 text-slate-400 transition group-open:rotate-180" aria-hidden="true" />
                </div>
              </summary>
              <div className="space-y-4 border-t border-slate-100 bg-slate-50/70 p-5 text-xs">
                <p className="text-sm leading-relaxed text-slate-700">{c.description}</p>
                <div className="grid gap-4 md:grid-cols-2">
                  <div>
                    <div className="text-[11px] font-bold uppercase tracking-wider text-navy-700">
                      Rule specification (deterministic)
                    </div>
                    <pre className="mt-1.5 overflow-x-auto rounded-xl bg-navy-950 p-3.5 font-mono text-[11px] text-slate-100">
                      {JSON.stringify(c.rule, null, 2)}
                    </pre>
                  </div>
                  <div className="space-y-2.5">
                    <div className="text-[11px] font-bold uppercase tracking-wider text-navy-700">
                      Citations & remediation
                    </div>
                    {c.citations.map((cit, i) => (
                      <div key={i} className="rounded-xl border border-slate-200 bg-white p-3">
                        <div className="font-bold text-navy-900">
                          {cit.source} — {cit.clause}
                        </div>
                        {cit.excerpt && (
                          <p className="mt-1 leading-relaxed text-slate-600">{cit.excerpt}</p>
                        )}
                      </div>
                    ))}
                    <div className="rounded-xl border border-emerald-200/70 bg-emerald-50/50 p-3 text-slate-700">
                      <span className="font-bold text-emerald-900">Remediation: </span>
                      {c.remediation}
                    </div>
                  </div>
                </div>
              </div>
            </details>
          ))
        )}
      </div>
    </AppShell>
  );
}
