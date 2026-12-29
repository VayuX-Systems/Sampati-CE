"use client";

import React, { useEffect, useRef, useState } from "react";
import { currentLocale, formatDateTime } from "@/i18n/locale";
import {
  CheckCircle2,
  Download,
  FileJson,
  FileSpreadsheet,
  FileText,
  Loader2,
  ShieldCheck,
} from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { CopyChip } from "@/components/CopyChip";
import { t } from "@/i18n";
import { api, downloadExportRecord, exportAndDownload } from "@/lib/api-client";
import type { ExportFormat, ExportRecord, FrameworkSummary } from "@/lib/openapi.types";

function formatScopeLabel(scope: Record<string, unknown>): string {
  const fw = typeof scope?.framework === "string" && scope.framework.trim() ? scope.framework.trim() : "All frameworks";
  const st = typeof scope?.status === "string" && scope.status.trim() ? scope.status.trim() : null;
  return st ? `${fw} · ${st}` : fw;
}

function formatBadgeClass(format: ExportFormat): string {
  switch (format) {
    case "pdf":
      return "bg-rose-50 text-rose-800 border border-rose-200/80";
    case "csv":
      return "bg-emerald-50 text-emerald-800 border border-emerald-200/80";
    default:
      return "bg-navy-50 text-navy-800 border border-navy-200/80";
  }
}

export default function ExportsPage() {
  const [exportsList, setExportsList] = useState<ExportRecord[]>([]);
  const [frameworks, setFrameworks] = useState<FrameworkSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const [frameworkFilter, setFrameworkFilter] = useState("");
  const [statusFilter, setStatusFilter] = useState("");
  const [activeFormat, setActiveFormat] = useState<ExportFormat | null>(null);
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [successMessage, setSuccessMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const inFlightRef = useRef(false);
  const downloadInFlightRef = useRef<string | null>(null);

  const load = async () => {
    try {
      const [expRows, fwRows] = await Promise.all([api.listExports(), api.listFrameworks()]);
      setExportsList(expRows);
      setFrameworks(fwRows);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load exports");
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    load();
  }, []);

  const handleQuickExport = async (format: ExportFormat) => {
    if (inFlightRef.current) return;
    inFlightRef.current = true;
    setActiveFormat(format);
    setError(null);
    setSuccessMessage(null);
    try {
      const { record, filename } = await exportAndDownload({
        format,
        framework: frameworkFilter || undefined,
        status: statusFilter || undefined,
      });
      setSuccessMessage(
        `Downloaded ${filename} (${record.row_count} ${record.row_count === 1 ? "row" : "rows"} · SHA-256: ${record.checksum.slice(0, 12)}...)`
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "Export failed");
    } finally {
      try {
        const expRows = await api.listExports();
        setExportsList(expRows);
      } catch {
        // Preserve any primary export/download error already surfaced above.
      }
      inFlightRef.current = false;
      setActiveFormat(null);
    }
  };

  const handleDownload = async (exp: ExportRecord) => {
    if (downloadInFlightRef.current !== null) return;
    downloadInFlightRef.current = exp.id;
    setDownloadingId(exp.id);
    setError(null);
    setSuccessMessage(null);
    try {
      const filename = await downloadExportRecord(exp);
      setSuccessMessage(`Downloaded ${filename} (SHA-256: ${exp.checksum.slice(0, 12)}...)`);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Download failed");
    } finally {
      downloadInFlightRef.current = null;
      setDownloadingId(null);
    }
  };

  const busy = activeFormat !== null;

  return (
    <AppShell>
      <div>
        <h1 className="text-2xl font-extrabold tracking-tight text-navy-900">
          {t("exports.title")}
        </h1>
        <p className="mt-1 text-sm text-slate-600">{t("exports.subtitle")}</p>
      </div>

      <section
        aria-labelledby="quick-export-heading"
        className="mt-6 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card"
      >
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div>
            <h2
              id="quick-export-heading"
              className="text-base font-bold tracking-tight text-navy-900"
            >
              {t("exports.quickExportTitle")}
            </h2>
            <p className="mt-0.5 text-xs text-slate-600">{t("exports.quickExportSubtitle")}</p>
          </div>
        </div>

        <div className="mt-4 grid gap-3 sm:grid-cols-2 lg:grid-cols-12 lg:items-end">
          <div className="lg:col-span-4">
            <label
              htmlFor="export-framework"
              className="block text-xs font-semibold text-navy-800"
            >
              Export framework scope
            </label>
            <select
              id="export-framework"
              value={frameworkFilter}
              disabled={busy}
              onChange={(e) => setFrameworkFilter(e.target.value)}
              className="mt-1.5 w-full rounded-xl border border-slate-300 bg-white px-3 py-2 text-xs font-semibold text-navy-800 shadow-2xs focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-navy-600 focus-visible:ring-offset-2 disabled:opacity-60"
            >
              <option value="">All frameworks</option>
              {frameworks.map((fw) => (
                <option key={`${fw.framework}-${fw.framework_version}`} value={fw.framework}>
                  {fw.framework} (v{fw.framework_version} · {fw.control_count} controls)
                </option>
              ))}
            </select>
          </div>

          <div className="lg:col-span-2">
            <label htmlFor="export-status" className="block text-xs font-semibold text-navy-800">
              Export status scope
            </label>
            <select
              id="export-status"
              value={statusFilter}
              disabled={busy}
              onChange={(e) => setStatusFilter(e.target.value)}
              className="mt-1.5 w-full rounded-xl border border-slate-300 bg-white px-3 py-2 text-xs font-semibold text-navy-800 shadow-2xs focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-navy-600 focus-visible:ring-offset-2 disabled:opacity-60"
            >
              <option value="">All statuses</option>
              <option value="pass">Pass only</option>
              <option value="fail">Fail only</option>
              <option value="partial">Partial only</option>
              <option value="unknown">Unknown only</option>
            </select>
          </div>

          <div className="flex flex-wrap items-center gap-2 sm:col-span-2 lg:col-span-6 lg:justify-end">
            <button
              type="button"
              disabled={busy}
              aria-busy={activeFormat === "pdf"}
              onClick={() => handleQuickExport("pdf")}
              className="inline-flex items-center gap-2 whitespace-nowrap rounded-xl bg-navy-600 px-3.5 py-2 text-sm font-semibold text-white shadow-sm transition hover:bg-navy-700 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-navy-600 focus-visible:ring-offset-2 disabled:opacity-60"
            >
              {activeFormat === "pdf" ? (
                <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
              ) : (
                <FileText className="h-4 w-4 text-saffron-300" aria-hidden="true" />
              )}
              {activeFormat === "pdf" ? "Generating PDF..." : t("exports.generatePdf")}
            </button>

            <button
              type="button"
              disabled={busy}
              aria-busy={activeFormat === "csv"}
              onClick={() => handleQuickExport("csv")}
              className="inline-flex items-center gap-2 whitespace-nowrap rounded-xl border border-navy-200 bg-white px-3.5 py-2 text-sm font-semibold text-navy-800 shadow-2xs transition hover:bg-navy-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-navy-600 focus-visible:ring-offset-2 disabled:opacity-60"
            >
              {activeFormat === "csv" ? (
                <Loader2 className="h-4 w-4 animate-spin text-emerald-600" aria-hidden="true" />
              ) : (
                <FileSpreadsheet className="h-4 w-4 text-emerald-600" aria-hidden="true" />
              )}
              {activeFormat === "csv" ? "Generating CSV..." : t("exports.generateCsv")}
            </button>

            <button
              type="button"
              disabled={busy}
              aria-busy={activeFormat === "json"}
              onClick={() => handleQuickExport("json")}
              className="inline-flex items-center gap-2 whitespace-nowrap rounded-xl border border-slate-300 bg-white px-3.5 py-2 text-sm font-semibold text-slate-700 shadow-2xs transition hover:bg-slate-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-navy-600 focus-visible:ring-offset-2 disabled:opacity-60"
            >
              {activeFormat === "json" ? (
                <Loader2 className="h-4 w-4 animate-spin text-navy-600" aria-hidden="true" />
              ) : (
                <FileJson className="h-4 w-4 text-slate-600" aria-hidden="true" />
              )}
              {activeFormat === "json" ? "Generating JSON..." : t("exports.generateJson")}
            </button>
          </div>
        </div>
      </section>

      {successMessage && (
        <div
          role="status"
          aria-live="polite"
          className="mt-4 flex items-center gap-2 rounded-xl border border-emerald-200 bg-emerald-50 px-4 py-3 text-sm text-emerald-900"
        >
          <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600" aria-hidden="true" />
          <span>{successMessage}</span>
        </div>
      )}

      {error && (
        <div
          role="alert"
          className="mt-4 rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800"
        >
          {error}
        </div>
      )}

      <div className="mt-6">
        <h2 className="text-sm font-bold uppercase tracking-wider text-navy-700">
          {t("exports.historyHeading")}
        </h2>

        {loading ? (
          <div
            role="status"
            aria-live="polite"
            className="mt-3 h-32 animate-pulse rounded-2xl bg-white shadow-card"
          >
            <span className="sr-only">Loading export history...</span>
          </div>
        ) : exportsList.length === 0 ? (
          <div className="mt-3 flex flex-col items-center rounded-2xl border border-dashed border-slate-300 bg-white p-10 text-center shadow-card">
            <ShieldCheck className="h-8 w-8 text-slate-400" aria-hidden="true" />
            <p className="mt-2 text-sm text-slate-600">
              No exports generated yet. Generate an audit-ready PDF, CSV, or JSON snapshot above.
            </p>
          </div>
        ) : (
          <>
            <div className="mt-3 space-y-3 md:hidden">
              {exportsList.map((exp) => {
                const isDownloading = downloadingId === exp.id;
                return (
                  <div
                    key={exp.id}
                    className="rounded-2xl border border-slate-200/80 bg-white p-4 shadow-card"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex flex-wrap items-center gap-2">
                        <span
                          className={`rounded px-2 py-0.5 font-mono text-xs font-bold uppercase ${formatBadgeClass(exp.format)}`}
                        >
                          {exp.format}
                        </span>
                        <span className="text-xs font-semibold text-slate-600">
                          {formatScopeLabel(exp.scope)}
                        </span>
                      </div>
                      <span className="tabular-nums text-xs font-semibold text-slate-600">
                        {exp.row_count} rows
                      </span>
                    </div>
                    <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2">
                      <CopyChip
                        value={exp.checksum}
                        display={exp.checksum.slice(0, 14)}
                        prefix="sha256:"
                      />
                      <button
                        type="button"
                        disabled={isDownloading}
                        aria-busy={isDownloading}
                        onClick={() => handleDownload(exp)}
                        aria-label={`Download ${exp.format.toUpperCase()} export ${exp.id.slice(0, 8)}`}
                        className="inline-flex items-center gap-1 rounded-lg border border-navy-200 bg-navy-50 px-3 py-1.5 text-xs font-semibold text-navy-700 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-navy-600 focus-visible:ring-offset-2 disabled:opacity-60"
                      >
                        {isDownloading ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                        ) : (
                          <Download className="h-3.5 w-3.5" aria-hidden="true" />
                        )}
                        {t("exports.download")}
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>

            <div className="mt-3 hidden overflow-hidden rounded-2xl border border-slate-200/80 bg-white shadow-card md:block">
              <table className="w-full text-left text-sm">
                <caption className="sr-only">Generated compliance exports</caption>
                <thead className="border-b border-slate-200 bg-slate-50/90 text-[11px] font-bold uppercase tracking-wider text-navy-700">
                  <tr>
                    <th scope="col" className="px-4 py-3.5">Format</th>
                    <th scope="col" className="px-4 py-3.5">Scope</th>
                    <th scope="col" className="px-4 py-3.5">Rows</th>
                    <th scope="col" className="px-4 py-3.5">SHA-256 Checksum</th>
                    <th scope="col" className="px-4 py-3.5">Created by</th>
                    <th scope="col" className="px-4 py-3.5">Created at</th>
                    <th scope="col" className="px-4 py-3.5 text-right">Action</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-100">
                  {exportsList.map((exp) => {
                    const isDownloading = downloadingId === exp.id;
                    return (
                      <tr key={exp.id} className="hover:bg-slate-50/70">
                        <td className="px-4 py-3.5">
                          <span
                            className={`rounded px-2 py-0.5 font-mono text-xs font-bold uppercase ${formatBadgeClass(exp.format)}`}
                          >
                            {exp.format}
                          </span>
                        </td>
                        <td className="px-4 py-3.5 text-xs font-semibold text-navy-800">
                          {formatScopeLabel(exp.scope)}
                        </td>
                        <td className="tabular-nums px-4 py-3.5 font-semibold text-navy-900">
                          {exp.row_count}
                        </td>
                        <td className="px-4 py-3.5">
                          <CopyChip value={exp.checksum} display={`${exp.checksum.slice(0, 20)}...`} />
                        </td>
                        <td className="px-4 py-3.5 text-xs font-medium text-slate-700">
                          {exp.created_by}
                        </td>
                        <td className="tabular-nums px-4 py-3.5 text-xs text-slate-600">
                          {formatDateTime(currentLocale(), exp.created_at)}
                        </td>
                        <td className="px-4 py-3.5 text-right">
                          <button
                            type="button"
                            disabled={isDownloading}
                            aria-busy={isDownloading}
                            onClick={() => handleDownload(exp)}
                            aria-label={`Download ${exp.format.toUpperCase()} export ${exp.id.slice(0, 8)}`}
                            className="inline-flex items-center gap-1.5 rounded-xl border border-navy-200 bg-white px-3 py-1.5 text-xs font-semibold text-navy-700 transition hover:bg-navy-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-navy-600 focus-visible:ring-offset-2 disabled:opacity-60"
                          >
                            {isDownloading ? (
                              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                            ) : (
                              <Download className="h-3.5 w-3.5" aria-hidden="true" />
                            )}
                            {t("exports.download")}
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </>
        )}
      </div>
    </AppShell>
  );
}
