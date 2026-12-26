"use client";

import React, { useEffect, useState } from "react";
import Link from "next/link";
import { RefreshCw } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { PostureRing } from "@/components/PostureRing";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import type { Overview } from "@/lib/openapi.types";

export default function OverviewPage() {
  const { hasRole } = useAuth();
  const [data, setData] = useState<Overview | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      setError(null);
      setData(await api.overview());
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load overview");
    }
  };

  useEffect(() => {
    load();
  }, []);

  const handleEvaluate = async () => {
    setRunning(true);
    setError(null);
    try {
      await api.evaluateAll();
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Evaluation failed");
    } finally {
      setRunning(false);
    }
  };

  return (
    <AppShell>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-bold text-navy-900">{t("overview.title")}</h1>
          <p className="mt-1 text-sm text-slate-600">
            {data ? `${data.organization_name} · ${data.entity_name} · ` : ""}
            {t("overview.subtitle")}
          </p>
        </div>
        {hasRole("editor") && (
          <button
            type="button"
            disabled={running}
            onClick={handleEvaluate}
            className="inline-flex items-center gap-2 rounded-lg bg-navy-600 px-4 py-2 text-sm font-semibold text-white hover:bg-navy-700 disabled:opacity-60"
          >
            <RefreshCw className={`h-4 w-4 ${running ? "animate-spin" : ""}`} aria-hidden="true" />
            {t("overview.runEvaluation")}
          </button>
        )}
      </div>

      {error && (
        <div role="alert" className="mt-4 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
          {error}
        </div>
      )}

      {data && (
        <div className="mt-6 space-y-6">
          <div className="grid gap-5 lg:grid-cols-3">
            <div className="rounded-xl border border-slate-200 bg-white p-6 shadow-sm lg:col-span-1">
              <PostureRing score={data.overall_posture_score} label={t("overview.postureScore")} />
            </div>

            <div className="grid grid-cols-2 gap-4 sm:grid-cols-4 lg:col-span-2">
              <MetricCard label={t("overview.controls")} value={data.total_controls} tone="navy" />
              <MetricCard label={t("overview.passing")} value={data.status_counts.pass || 0} tone="emerald" />
              <MetricCard label={t("overview.failing")} value={data.status_counts.fail || 0} tone="red" />
              <MetricCard label={t("overview.unknown")} value={data.status_counts.unknown || 0} tone="slate" />
              <MetricCard label={t("overview.partial")} value={data.status_counts.partial || 0} tone="amber" />
              <MetricCard label={t("overview.pluginsConnected")} value={data.plugin_counts.total || 0} tone="navy" />
              <MetricCard label="Healthy plugins" value={data.plugin_counts.healthy || 0} tone="emerald" />
              <MetricCard
                label="Degraded / Error"
                value={(data.plugin_counts.degraded || 0) + (data.plugin_counts.error || 0)}
                tone="red"
              />
            </div>
          </div>

          <section className="rounded-xl border border-slate-200 bg-white p-6 shadow-sm">
            <div className="flex items-center justify-between">
              <h2 className="text-base font-bold text-navy-900">{t("overview.frameworks")}</h2>
              <Link href="/findings" className="text-xs font-semibold text-navy-600 hover:underline">
                View findings →
              </Link>
            </div>
            {data.frameworks.length === 0 ? (
              <p className="mt-3 text-sm text-slate-500">{t("overview.noFrameworks")}</p>
            ) : (
              <div className="mt-4 space-y-4">
                {data.frameworks.map((fw) => (
                  <div key={fw.framework} className="rounded-lg border border-slate-200 p-4">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div>
                        <span className="font-bold text-navy-900">{fw.framework}</span>
                        <span className="ml-2 text-xs text-slate-500">v{fw.framework_version}</span>
                      </div>
                      <span className="text-sm font-bold text-navy-700">
                        {fw.posture_score.toFixed(1)}% ({fw.pass_count}/{fw.control_count} passing)
                      </span>
                    </div>
                    <div className="mt-2 h-2.5 w-full overflow-hidden rounded-full bg-slate-100">
                      <div
                        className="h-full rounded-full bg-navy-600 transition-all"
                        style={{ width: `${Math.min(100, fw.posture_score)}%` }}
                      />
                    </div>
                    <div className="mt-2 flex flex-wrap gap-4 text-xs text-slate-600">
                      <span className="text-emerald-700">Pass: {fw.pass_count}</span>
                      <span className="text-red-700">Fail: {fw.fail_count}</span>
                      <span className="text-amber-700">Partial: {fw.partial_count}</span>
                      <span className="text-slate-600">Unknown: {fw.unknown_count}</span>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </section>

          <section className="rounded-xl border border-slate-200 bg-white p-6 shadow-sm">
            <div className="flex items-center justify-between">
              <h2 className="text-base font-bold text-navy-900">{t("overview.recentActivity")}</h2>
              <Link href="/settings" className="text-xs font-semibold text-navy-600 hover:underline">
                Full audit log →
              </Link>
            </div>
            <ul className="mt-3 divide-y divide-slate-100">
              {data.recent_audit_events.map((ev) => (
                <li key={ev.id} className="flex flex-wrap items-center justify-between gap-2 py-2.5 text-xs">
                  <div>
                    <code className="rounded bg-navy-50 px-1.5 py-0.5 font-mono font-semibold text-navy-700">
                      {ev.action}
                    </code>
                    <span className="ml-2 text-slate-600">by {ev.actor}</span>
                  </div>
                  <span className="text-slate-500">{new Date(ev.at).toLocaleString()}</span>
                </li>
              ))}
            </ul>
          </section>
        </div>
      )}
    </AppShell>
  );
}

function MetricCard({
  label,
  value,
  tone,
}: {
  label: string;
  value: number;
  tone: "navy" | "emerald" | "red" | "amber" | "slate";
}) {
  const accent = {
    navy: "border-t-navy-600 text-navy-800",
    emerald: "border-t-emerald-500 text-emerald-800",
    red: "border-t-red-500 text-red-800",
    amber: "border-t-saffron-400 text-amber-800",
    slate: "border-t-slate-400 text-slate-800",
  }[tone];

  return (
    <div className={`rounded-xl border border-slate-200 border-t-4 bg-white p-4 shadow-sm ${accent}`}>
      <div className="text-xs font-medium text-slate-500">{label}</div>
      <div className="mt-1 text-2xl font-bold">{value}</div>
    </div>
  );
}
