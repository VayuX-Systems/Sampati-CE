"use client";

import React, { useEffect, useState } from "react";
import { Download, FileJson, FileSpreadsheet } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import type { ExportRecord } from "@/lib/openapi.types";

export default function ExportsPage() {
  const [exportsList, setExportsList] = useState<ExportRecord[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      setExportsList(await api.listExports());
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load exports");
    }
  };

  useEffect(() => {
    load();
  }, []);

  const handleCreate = async (format: "csv" | "json") => {
    setBusy(true);
    setError(null);
    try {
      await api.createExport(format);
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
          <h1 className="text-2xl font-bold text-navy-900">{t("exports.title")}</h1>
          <p className="mt-1 text-sm text-slate-600">{t("exports.subtitle")}</p>
        </div>
        <div className="flex gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={() => handleCreate("csv")}
            className="inline-flex items-center gap-2 rounded-lg border border-navy-200 bg-white px-4 py-2 text-sm font-semibold text-navy-800 hover:bg-navy-50"
          >
            <FileSpreadsheet className="h-4 w-4" aria-hidden="true" />
            {t("exports.generateCsv")}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => handleCreate("json")}
            className="inline-flex items-center gap-2 rounded-lg bg-navy-600 px-4 py-2 text-sm font-semibold text-white hover:bg-navy-700"
          >
            <FileJson className="h-4 w-4" aria-hidden="true" />
            {t("exports.generateJson")}
          </button>
        </div>
      </div>

      {error && (
        <div role="alert" className="mt-4 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
          {error}
        </div>
      )}

      <div className="mt-6 overflow-hidden rounded-xl border border-slate-200 bg-white shadow-sm">
        <table className="w-full text-left text-sm">
          <thead className="border-b border-slate-200 bg-navy-50/70 text-xs font-semibold uppercase tracking-wide text-navy-700">
            <tr>
              <th className="px-4 py-3">Format</th>
              <th className="px-4 py-3">Rows</th>
              <th className="px-4 py-3">SHA-256 Checksum</th>
              <th className="px-4 py-3">Created by</th>
              <th className="px-4 py-3">Created at</th>
              <th className="px-4 py-3 text-right">Action</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-slate-100">
            {exportsList.length === 0 ? (
              <tr>
                <td colSpan={6} className="px-4 py-10 text-center text-sm text-slate-500">
                  No exports generated yet.
                </td>
              </tr>
            ) : (
              exportsList.map((exp) => (
                <tr key={exp.id}>
                  <td className="px-4 py-3 font-mono text-xs font-semibold uppercase text-navy-700">
                    {exp.format}
                  </td>
                  <td className="px-4 py-3">{exp.row_count}</td>
                  <td className="px-4 py-3 font-mono text-xs text-slate-600">
                    {exp.checksum.slice(0, 20)}...
                  </td>
                  <td className="px-4 py-3 text-xs text-slate-600">{exp.created_by}</td>
                  <td className="px-4 py-3 text-xs text-slate-500">
                    {new Date(exp.created_at).toLocaleString()}
                  </td>
                  <td className="px-4 py-3 text-right">
                    <button
                      type="button"
                      onClick={() => handleDownload(exp)}
                      className="inline-flex items-center gap-1 rounded-lg border border-navy-200 px-3 py-1 text-xs font-semibold text-navy-700 hover:bg-navy-50"
                    >
                      <Download className="h-3.5 w-3.5" aria-hidden="true" />
                      {t("exports.download")}
                    </button>
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>
    </AppShell>
  );
}
