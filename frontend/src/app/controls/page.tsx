"use client";

import React, { useEffect, useState } from "react";
import { Sparkles } from "lucide-react";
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
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .listControls()
      .then(setControls)
      .catch((err) => setError(err instanceof Error ? err.message : "Failed to load controls"));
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
          <h1 className="text-2xl font-bold text-navy-900">{t("controls.title")}</h1>
          <p className="mt-1 text-sm text-slate-600">{t("controls.subtitle")}</p>
        </div>
        <select
          aria-label="Filter controls by framework"
          value={frameworkFilter}
          onChange={(e) => setFrameworkFilter(e.target.value)}
          className="rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm"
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
        <div role="alert" className="mt-4 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
          {error}
        </div>
      )}

      <section className="mt-6 rounded-xl border border-saffron-200 bg-saffron-50/60 p-5 shadow-sm">
        <div className="flex items-center gap-2 text-sm font-bold text-saffron-700">
          <Sparkles className="h-4 w-4" aria-hidden="true" />
          <h2>{t("controls.assistantHeading")}</h2>
        </div>
        <p className="mt-1 text-xs text-saffron-700">{t("controls.confirmWarning")}</p>
        <form onSubmit={handleSuggest} className="mt-3 space-y-2.5">
          <textarea
            rows={3}
            required
            value={policyText}
            onChange={(e) => setPolicyText(e.target.value)}
            placeholder={t("controls.assistantPlaceholder")}
            className="w-full rounded-lg border border-saffron-200 bg-white px-3 py-2 text-sm"
          />
          <button
            type="submit"
            disabled={busy}
            className="rounded-lg bg-navy-600 px-4 py-2 text-xs font-semibold text-white hover:bg-navy-700 disabled:opacity-60"
          >
            {busy ? "Analyzing..." : t("controls.suggestButton")}
          </button>
        </form>

        {suggestions && (
          <div className="mt-4 space-y-2 rounded-lg border border-saffron-200 bg-white p-4 text-xs">
            <div className="font-semibold text-navy-800">
              Mode: {suggestions.mode} · Redacted PII: {JSON.stringify(suggestions.pii_redacted_counts)}
            </div>
            <p className="text-slate-600">{suggestions.note}</p>
            {suggestions.suggestions.length === 0 ? (
              <p className="text-slate-500">No candidate controls matched that excerpt.</p>
            ) : (
              <ul className="divide-y divide-slate-100">
                {suggestions.suggestions.map((s) => (
                  <li key={`${s.framework}-${s.control_id}`} className="py-2">
                    <span className="font-mono font-semibold text-navy-700">{s.control_id}</span>{" "}
                    <span className="font-semibold text-navy-900">{s.title}</span>{" "}
                    <span className="text-slate-500">({s.framework} · score {s.score})</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </section>

      <div className="mt-6 space-y-3">
        {visible.length === 0 ? (
          <div className="rounded-xl border border-slate-200 bg-white p-6 text-sm text-slate-500">
            No compliance controls synced yet.
          </div>
        ) : (
          visible.map((c) => (
            <details key={c.id} className="rounded-xl border border-slate-200 bg-white shadow-sm">
              <summary className="flex cursor-pointer flex-wrap items-center justify-between gap-2 px-5 py-3.5 text-sm">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="font-mono text-xs font-semibold text-navy-700">
                    {c.control_id}
                  </span>
                  <span className="font-semibold text-navy-900">{c.title}</span>
                  <SeverityBadge severity={c.severity} />
                </div>
                <div className="flex items-center gap-2 text-xs text-slate-500">
                  <span className="rounded bg-navy-50 px-2 py-0.5 font-mono text-[11px] font-semibold text-navy-700">
                    {String(c.rule.engine || "yaml")}
                  </span>
                  <span>
                    {c.framework} v{c.framework_version}
                  </span>
                </div>
              </summary>
              <div className="space-y-3 border-t border-slate-100 bg-slate-50 p-4 text-xs">
                <p className="text-slate-700">{c.description}</p>
                <div className="grid gap-3 md:grid-cols-2">
                  <div>
                    <div className="font-semibold text-navy-800">Rule specification (deterministic)</div>
                    <pre className="mt-1 overflow-x-auto rounded bg-navy-900 p-3 text-[11px] text-slate-100">
                      {JSON.stringify(c.rule, null, 2)}
                    </pre>
                  </div>
                  <div>
                    <div className="font-semibold text-navy-800">Citations & remediation</div>
                    {c.citations.map((cit, i) => (
                      <div key={i} className="mt-1 rounded border border-slate-200 bg-white p-2">
                        <div className="font-semibold text-navy-700">
                          {cit.source} — {cit.clause}
                        </div>
                        {cit.excerpt && <p className="mt-0.5 text-slate-600">{cit.excerpt}</p>}
                      </div>
                    ))}
                    <p className="mt-2 text-slate-700">{c.remediation}</p>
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
