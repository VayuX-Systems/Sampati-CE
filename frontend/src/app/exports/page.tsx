"use client";

import React, { useEffect, useState } from "react";
import { Download, FileJson, FileSpreadsheet, ShieldCheck } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { CopyChip } from "@/components/CopyChip";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import type { Control, ExportRecord } from "@/lib/openapi.types";

export default function ExportsPage() {
  const [exportsList, setExportsList] = useState<ExportRecord[]>([]);
  const [controls, setControls] = useState<Control[]>([]);
  const [frameworkFilter, setFrameworkFilter] = useState("");
  const [statusFilter, setStatusFilter] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      const [expRows, ctrlRows] = await Promise.all([api.listExports(), api.listControls()]);
      setExportsList(expRows);
      setControls(ctrlRows);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load exports");
    }
  };

  useEffect(() => {
    load();
  }, []);

  const frameworks = Array.from(new Set(controls.map((c) => c.framework))).sort();

  const handleCreate = async (format: "csv" | "json") => {
    setBusy(true);
    setError(null);
    try {
      await api.createExport(format, frameworkFilter || undefined, statusFilter || undefined);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Export failed");
    } finally {
      setBusy(false);
    }
  };

  const handleDownload = async (exp: ExportRecord) => {
    setError(null);
    try {
      const token =
        typeof window !== "undefined" ? window.localStorage.getItem("sampati_token") : null;
      const resp = await fetch(api.downloadExportUrl(exp.id), {
        credentials: "include",
        headers: token ? { Authorization: `Bearer ${token}` } : undefined,
      });
      if (!resp.ok) throw new Error(`Download failed (${resp.status})`);
      const blob = await resp.blob();
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `sampati-export-${exp.id.slice(0, 8)}.${exp.format}`;
      a.click();
      URL.revokeObjectURL(url);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Download failed");
    }
  };

  return (
    <AppShell>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-extrabold tracking-tight text-navy-900">
            {t("exports.title")}
          </h1>
          <p className="mt-1 text-sm text-slate-600">{t("exports.subtitle")}</p>
        </div>
        <div className="flex flex-wrap items-center gap-2.5">
          <select
            aria-label="Export framework scope"
            value={frameworkFilter}
            onChange={(e) => setFrameworkFilter(e.target.value)}
            className="rounded-xl border border-slate-300 bg-white px-3 py-2 text-xs font-semibold text-navy-800 shadow-2xs"
          >
            <option value="">All frameworks</option>
            {frameworks.map((fw) => (
              <option key={fw} value={fw}>
                {fw}
              </option>
            ))}
          </select>
          <select
            aria-label="Export status scope"
            value={statusFilter}
            onChange={(e) => setStatusFilter(e.target.value)}
            className="rounded-xl border border-slate-300 bg-white px-3 py-2 text-xs font-semibold text-navy-800 shadow-2xs"
          >
            <option value="">All statuses</option>
            <option value="pass">Pass only</option>
            <option value="fail">Fail only</option>
            <option value="partial">Partial only</option>
            <option value="unknown">Unknown only</option>
          </select>
          <button
            type="button"
            disabled={busy}
            onClick={() => handleCreate("csv")}
            className="inline-flex items-center gap-2 rounded-xl border border-navy-200 bg-white px-4 py-2 text-sm font-semibold text-navy-800 shadow-2xs transition hover:bg-navy-50 disabled:opacity-60"
          >
            <FileSpreadsheet className="h-4 w-4 text-emerald-600" aria-hidden="true" />
            {t("exports.generateCsv")}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => handleCreate("json")}
            className="inline-flex items-center gap-2 rounded-xl bg-navy-600 px-4 py-2 text-sm font-semibold text-white shadow-sm transition hover:bg-navy-700 disabled:opacity-60"
          >
            <FileJson className="h-4 w-4 text-saffron-300" aria-hidden="true" />
            {t("exports.generateJson")}
          </button>
        </div>
      </div>

      {error && (
        <div role="alert" className="mt-4 rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800">
          {error}
        </div>
      )}

      {exportsList.length === 0 ? (
        <div className="mt-6 flex flex-col items-center rounded-2xl border border-dashed border-slate-300 bg-white p-10 text-center shadow-card">
          <ShieldCheck className="h-8 w-8 text-slate-400" aria-hidden="true" />
          <p className="mt-2 text-sm text-slate-500">
            No exports generated yet. Generate a verified CSV or JSON audit snapshot above.
          </p>
        </div>
      ) : (
        <>
          <div className="mt-6 space-y-3 md:hidden">
            {exportsList.map((exp) => (
              <div key={exp.id} className="rounded-2xl border border-slate-200/80 bg-white p-4 shadow-card">
                <div className="flex items-center justify-between gap-2">
                  <span className="rounded bg-navy-100 px-2 py-0.5 font-mono text-xs font-bold uppercase text-navy-800">
                    {exp.format}
                  </span>
                  <span className="tabular-nums text-xs font-semibold text-slate-600">
                    {exp.row_count} rows
                  </span>
                </div>
                <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2">
                  <CopyChip value={exp.checksum} display={exp.checksum.slice(0, 14)} prefix="sha256:" />
                  <button
                    type="button"
                    onClick={() => handleDownload(exp)}
                    className="inline-flex items-center gap-1 rounded-lg border border-navy-200 bg-navy-50 px-3 py-1.5 text-xs font-semibold text-navy-700"
                  >
                    <Download className="h-3.5 w-3.5" aria-hidden="true" />
                    {t("exports.download")}
                  </button>
                </div>
              </div>
            ))}
          </div>

          <div className="mt-6 hidden overflow-hidden rounded-2xl border border-slate-200/80 bg-white shadow-card md:block">
            <table className="w-full text-left text-sm">
              <thead className="border-b border-slate-200 bg-slate-50/90 text-[11px] font-bold uppercase tracking-wider text-navy-700">
                <tr>
                  <th className="px-4 py-3.5">Format</th>
                  <th className="px-4 py-3.5">Rows</th>
                  <th className="px-4 py-3.5">SHA-256 Checksum</th>
                  <th className="px-4 py-3.5">Created by</th>
                  <th className="px-4 py-3.5">Created at</th>
                  <th className="px-4 py-3.5 text-right">Action</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-100">
                {exportsList.map((exp) => (
                  <tr key={exp.id} className="hover:bg-slate-50/70">
                    <td className="px-4 py-3.5">
                      <span className="rounded bg-navy-50 px-2 py-0.5 font-mono text-xs font-bold uppercase text-navy-800">
                        {exp.format}
                      </span>
                    </td>
                    <td className="tabular-nums px-4 py-3.5 font-semibold text-navy-900">
                      {exp.row_count}
                    </td>
                    <td className="px-4 py-3.5">
                      <CopyChip value={exp.checksum} display={`${exp.checksum.slice(0, 20)}...`} />
                    </td>
                    <td className="px-4 py-3.5 text-xs font-medium text-slate-700">{exp.created_by}</td>
                    <td className="tabular-nums px-4 py-3.5 text-xs text-slate-500">
                      {new Date(exp.created_at).toLocaleString()}
                    </td>
                    <td className="px-4 py-3.5 text-right">
                      <button
                        type="button"
                        onClick={() => handleDownload(exp)}
                        className="inline-flex items-center gap-1.5 rounded-xl border border-navy-200 bg-white px-3 py-1.5 text-xs font-semibold text-navy-700 transition hover:bg-navy-50"
                      >
                        <Download className="h-3.5 w-3.5" aria-hidden="true" />
                        {t("exports.download")}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
    </AppShell>
  );
}
