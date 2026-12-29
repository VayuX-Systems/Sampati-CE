"use client";

import React, { useEffect, useRef, useState } from "react";
import { currentLocale, formatDateTime } from "@/i18n/locale";
import { CheckCircle2, ChevronDown, Download, FileCheck2, Upload } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { CopyChip } from "@/components/CopyChip";
import { t } from "@/i18n";
import { api, downloadWithAuth } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import type { Control, EvidenceRecord, ManualEvidence } from "@/lib/openapi.types";

export default function EvidencePage() {
  const { hasRole } = useAuth();
  const [tab, setTab] = useState<"collected" | "manual">("collected");
  const tabRefs = useRef<Record<"collected" | "manual", HTMLButtonElement | null>>({
    collected: null,
    manual: null,
  });
  const handleTabKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>, current: "collected" | "manual") => {
    const order: Array<"collected" | "manual"> = ["collected", "manual"];
    const idx = order.indexOf(current);
    let next: "collected" | "manual" | null = null;
    if (e.key === "ArrowRight") next = order[(idx + 1) % order.length];
    else if (e.key === "ArrowLeft") next = order[(idx - 1 + order.length) % order.length];
    else if (e.key === "Home") next = order[0];
    else if (e.key === "End") next = order[order.length - 1];
    if (!next) return;
    e.preventDefault();
    setTab(next);
    tabRefs.current[next]?.focus();
  };
  const [collected, setCollected] = useState<EvidenceRecord[]>([]);
  const [manual, setManual] = useState<ManualEvidence[]>([]);
  const [controls, setControls] = useState<Control[]>([]);
  const [controlId, setControlId] = useState("");
  const [title, setTitle] = useState("");
  const [docRef, setDocRef] = useState("");
  const [summary, setSummary] = useState("");
  const [expiresAt, setExpiresAt] = useState("");
  const [uploadFile, setUploadFile] = useState<File | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      const [c, m, ctrls] = await Promise.all([
        api.listEvidence(),
        api.listManualEvidence(),
        api.listControls(),
      ]);
      setCollected(c);
      setManual(m);
      setControls(ctrls);
      const defaultCtrl = ctrls.find((x) => x.manual_evidence !== null) || ctrls[0];
      if (defaultCtrl && !controlId) setControlId(defaultCtrl.control_id);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load evidence");
    }
  };

  useEffect(() => {
    load();
  }, []);

  const handleManualSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setMessage(null);
    try {
      const expIso = expiresAt ? `${expiresAt}T23:59:59Z` : undefined;
      if (uploadFile) {
        const fd = new FormData();
        fd.append("control_id", controlId);
        fd.append("title", title);
        fd.append("summary", summary);
        if (expIso) fd.append("expires_at", expIso);
        fd.append("file", uploadFile);
        await api.uploadManualEvidence(fd);
        const uploadedName = uploadFile.name;
        setTitle("");
        setDocRef("");
        setSummary("");
        setExpiresAt("");
        setUploadFile(null);
        if (fileInputRef.current) fileInputRef.current.value = "";
        await load();
        setMessage(`Uploaded '${uploadedName}' (SHA-256 verified) and re-evaluated ${controlId}.`);
      } else {
        await api.createManualEvidence({
          control_id: controlId,
          title,
          document_ref: docRef,
          file_type: "pdf",
          summary,
          expires_at: expIso,
        });
        setTitle("");
        setDocRef("");
        setSummary("");
        setExpiresAt("");
        await load();
        setMessage(`Recorded manual evidence for ${controlId} and re-evaluated control.`);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to record manual evidence");
    }
  };

  const handleDownloadBlob = async (m: ManualEvidence) => {
    setError(null);
    try {
      await downloadWithAuth(
        `/v1/evidence/manual/${m.id}/download`,
        m.original_filename || `evidence-${m.id.slice(0, 8)}.${m.file_type}`
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "Download failed");
    }
  };

  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});
  const toggleExpanded = (id: string) =>
    setExpandedIds((prev) => ({ ...prev, [id]: !prev[id] }));

  return (
    <AppShell>
      <div>
        <h1 className="text-2xl font-extrabold tracking-tight text-navy-900">
          {t("evidence.title")}
        </h1>
        <p className="mt-1 text-sm text-slate-600">{t("evidence.subtitle")}</p>
      </div>

      <div
        role="tablist"
        aria-label="Evidence views"
        className="mt-5 inline-flex rounded-xl border border-slate-200 bg-white p-1 shadow-2xs"
      >
        {(["collected", "manual"] as const).map((key) => (
          <button
            key={key}
            ref={(el) => {
              tabRefs.current[key] = el;
            }}
            id={`evidence-tab-${key}`}
            type="button"
            role="tab"
            aria-selected={tab === key}
            aria-controls={`evidence-panel-${key}`}
            tabIndex={tab === key ? 0 : -1}
            onKeyDown={(e) => handleTabKeyDown(e, key)}
            onClick={() => setTab(key)}
            className={`rounded-lg px-4 py-2 text-xs font-bold transition ${
              tab === key
                ? "bg-navy-600 text-white shadow-sm"
                : "text-slate-600 hover:text-navy-900"
            }`}
          >
            {key === "collected"
              ? `${t("evidence.collectedTab")} (${collected.length})`
              : `${t("evidence.manualTab")} (${manual.length})`}
          </button>
        ))}
      </div>

      {message && (
        <div
          role="status"
          className="mt-4 flex items-center gap-2 rounded-xl border border-emerald-200 bg-emerald-50 px-4 py-3 text-sm font-medium text-emerald-800"
        >
          <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600" aria-hidden="true" />
          <span>{message}</span>
        </div>
      )}
      {error && (
        <div role="alert" className="mt-4 rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800">
          {error}
        </div>
      )}

      {tab === "collected" ? (
        <div
          id="evidence-panel-collected"
          role="tabpanel"
          aria-labelledby="evidence-tab-collected"
          className="mt-5 space-y-3"
        >
          {collected.length === 0 ? (
            <div className="flex flex-col items-center rounded-2xl border border-dashed border-slate-300 bg-white p-10 text-center shadow-card">
              <FileCheck2 className="h-8 w-8 text-slate-400" aria-hidden="true" />
              <p className="mt-2 text-sm text-slate-500">
                No collected evidence yet. Connect a platform plugin and run collection.
              </p>
            </div>
          ) : (
            collected.map((ev) => {
              const isOpen = Boolean(expandedIds[ev.id]);
              return (
                <div
                  key={ev.id}
                  className="overflow-hidden rounded-2xl border border-slate-200/80 bg-white shadow-card transition hover:border-navy-200"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 px-5 py-3.5 text-sm">
                    <button
                      type="button"
                      onClick={() => toggleExpanded(ev.id)}
                      aria-expanded={isOpen}
                      className="flex min-w-0 flex-1 flex-wrap items-center gap-2 text-left"
                    >
                      <span className="rounded bg-navy-50 px-2 py-0.5 font-mono text-xs font-bold text-navy-700">
                        {ev.evidence_type}
                      </span>
                      <span className="font-bold text-navy-900">{ev.resource_name}</span>
                      <code className="font-mono text-xs text-slate-500">{ev.resource_id}</code>
                      {ev.supersedes_id && (
                        <span className="rounded bg-saffron-100 px-1.5 py-0.5 text-[10px] font-bold text-saffron-700">
                          supersedes prior
                        </span>
                      )}
                    </button>
                    <div className="flex shrink-0 flex-wrap items-center gap-3 text-xs text-slate-500">
                      <CopyChip
                        value={ev.content_hash}
                        display={ev.content_hash.slice(0, 12)}
                        prefix="sha256:"
                      />
                      <span className="tabular-nums">{formatDateTime(currentLocale(), ev.collected_at)}</span>
                      <span
                        onClick={() => toggleExpanded(ev.id)}
                        aria-hidden="true"
                        className="cursor-pointer rounded p-1 text-slate-600 hover:bg-slate-100 hover:text-navy-700"
                      >
                        <ChevronDown
                          className={`h-4 w-4 transition ${isOpen ? "rotate-180" : ""}`}
                          aria-hidden="true"
                        />
                      </span>
                    </div>
                  </div>
                  {isOpen && (
                    <div className="grid gap-4 border-t border-slate-100 bg-slate-50/70 p-4 md:grid-cols-2">
                      <div>
                        <div className="text-[11px] font-bold uppercase tracking-wider text-navy-700">
                          Normalized schema v{ev.schema_version}
                        </div>
                        <pre className="mt-1.5 overflow-x-auto rounded-xl bg-navy-950 p-3.5 font-mono text-xs text-slate-100">
                          {JSON.stringify(ev.normalized, null, 2)}
                        </pre>
                      </div>
                      <div>
                        <div className="text-[11px] font-bold uppercase tracking-wider text-navy-700">
                          Raw (secrets redacted)
                        </div>
                        <pre className="mt-1.5 overflow-x-auto rounded-xl bg-slate-900 p-3.5 font-mono text-xs text-slate-100">
                          {JSON.stringify(ev.raw, null, 2)}
                        </pre>
                      </div>
                    </div>
                  )}
                </div>
              );
            })
          )}
        </div>
      ) : (
        <div
          id="evidence-panel-manual"
          role="tabpanel"
          aria-labelledby="evidence-tab-manual"
          className="mt-5 grid gap-6 lg:grid-cols-3"
        >
          {hasRole("editor") && (
            <form
              onSubmit={handleManualSubmit}
              className="space-y-3.5 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card"
            >
              <h2 className="text-sm font-bold text-navy-900">{t("evidence.submitManual")}</h2>
              <div>
                <label htmlFor="manual-ctrl" className="block text-xs font-bold text-navy-800">
                  Control
                </label>
                <select
                  id="manual-ctrl"
                  value={controlId}
                  onChange={(e) => setControlId(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-slate-300 bg-white px-3 py-2 text-sm"
                >
                  {controls.map((c) => (
                    <option key={c.id} value={c.control_id}>
                      {c.control_id} — {c.title}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label htmlFor="manual-title" className="block text-xs font-bold text-navy-800">
                  Document title
                </label>
                <input
                  id="manual-title"
                  required
                  placeholder="e.g. Incident Response Policy 2026"
                  value={title}
                  onChange={(e) => setTitle(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-2 text-sm focus:bg-white"
                />
              </div>
              <div>
                <label htmlFor="manual-file" className="block text-xs font-bold text-navy-800">
                  Upload policy file (max 10 MB)
                </label>
                <input
                  ref={fileInputRef}
                  id="manual-file"
                  type="file"
                  accept=".pdf,.md,.txt,.docx,.png,.jpg,.jpeg,.csv,.json"
                  onChange={(e) => setUploadFile(e.target.files?.[0] || null)}
                  className="mt-1 w-full rounded-xl border border-dashed border-navy-200 bg-navy-50/40 px-3 py-2 text-xs file:mr-3 file:rounded-lg file:border-0 file:bg-navy-600 file:px-2.5 file:py-1 file:text-xs file:font-semibold file:text-white hover:file:bg-navy-700"
                />
              </div>
              {!uploadFile && (
                <div>
                  <label htmlFor="manual-ref" className="block text-xs font-bold text-navy-800">
                    Or document reference / URL
                  </label>
                  <input
                    id="manual-ref"
                    required={!uploadFile}
                    value={docRef}
                    onChange={(e) => setDocRef(e.target.value)}
                    placeholder="policies/incident-response-v1.pdf"
                    className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-2 text-sm focus:bg-white"
                  />
                </div>
              )}
              <div>
                <label htmlFor="manual-summary" className="block text-xs font-bold text-navy-800">
                  Reviewer summary
                </label>
                <textarea
                  id="manual-summary"
                  rows={2}
                  placeholder="Approved during annual board review..."
                  value={summary}
                  onChange={(e) => setSummary(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-2 text-sm focus:bg-white"
                />
              </div>
              <div>
                <label htmlFor="manual-expiry" className="block text-xs font-bold text-navy-800">
                  Review expiry date (optional)
                </label>
                <input
                  id="manual-expiry"
                  type="date"
                  value={expiresAt}
                  onChange={(e) => setExpiresAt(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-2 text-sm focus:bg-white"
                />
              </div>
              <button
                type="submit"
                disabled={!controlId}
                className="inline-flex w-full items-center justify-center gap-2 rounded-xl bg-navy-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm transition hover:bg-navy-700 disabled:opacity-60"
              >
                <Upload className="h-4 w-4" aria-hidden="true" />
                {uploadFile ? "Upload & evaluate" : t("evidence.submitManual")}
              </button>
            </form>
          )}
          <div className="space-y-3 lg:col-span-2">
            {manual.length === 0 ? (
              <div className="rounded-2xl border border-dashed border-slate-300 bg-white p-8 text-center text-sm text-slate-500">
                No manual evidence attestations recorded yet.
              </div>
            ) : (
              manual.map((m) => (
                <div key={m.id} className="rounded-2xl border border-slate-200/80 bg-white p-4 shadow-card">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <span className="rounded bg-navy-50 px-2 py-0.5 font-mono text-xs font-bold text-navy-700">
                        {m.control_id}
                      </span>
                      <span className="ml-2 font-bold text-navy-900">{m.title}</span>
                    </div>
                    <CopyChip value={m.content_hash} display={m.content_hash.slice(0, 12)} prefix="sha256:" />
                  </div>
                  {m.summary && <p className="mt-2 text-xs leading-relaxed text-slate-600">{m.summary}</p>}
                  <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-slate-100 pt-2.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-mono text-[11px] text-navy-700">
                        {m.original_filename
                          ? `${m.original_filename} (${Math.max(1, Math.round((m.size_bytes || 0) / 1024))} KB)`
                          : m.document_ref}
                      </span>
                      {m.expires_at && (
                        <span className="tabular-nums rounded bg-saffron-50 px-2 py-0.5 text-[10px] font-semibold text-saffron-700">
                          Expires {formatDateTime(currentLocale(), m.expires_at)}
                        </span>
                      )}
                    </div>
                    {m.storage_key && (
                      <button
                        type="button"
                        onClick={() => handleDownloadBlob(m)}
                        aria-label={`Download ${m.original_filename || m.title}`}
                        className="inline-flex items-center gap-1 rounded-lg border border-navy-200 bg-navy-50 px-2.5 py-1 text-[11px] font-semibold text-navy-700 transition hover:bg-navy-100"
                      >
                        <Download className="h-3 w-3" aria-hidden="true" />
                        Download
                      </button>
                    )}
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </AppShell>
  );
}
