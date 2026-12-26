"use client";

import React, { useEffect, useRef, useState } from "react";
import { Download, Upload } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { t } from "@/i18n";
import { api, downloadWithAuth } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import type { Control, EvidenceRecord, ManualEvidence } from "@/lib/openapi.types";

export default function EvidencePage() {
  const { hasRole } = useAuth();
  const [tab, setTab] = useState<"collected" | "manual">("collected");
  const [collected, setCollected] = useState<EvidenceRecord[]>([]);
  const [manual, setManual] = useState<ManualEvidence[]>([]);
  const [controls, setControls] = useState<Control[]>([]);
  const [controlId, setControlId] = useState("");
  const [title, setTitle] = useState("");
  const [docRef, setDocRef] = useState("");
  const [summary, setSummary] = useState("");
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
      if (uploadFile) {
        const fd = new FormData();
        fd.append("control_id", controlId);
        fd.append("title", title);
        fd.append("summary", summary);
        fd.append("file", uploadFile);
        await api.uploadManualEvidence(fd);
        const uploadedName = uploadFile.name;
        setTitle("");
        setDocRef("");
        setSummary("");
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
        });
        setTitle("");
        setDocRef("");
        setSummary("");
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

  return (
    <AppShell>
      <div>
        <h1 className="text-2xl font-bold text-navy-900">{t("evidence.title")}</h1>
        <p className="mt-1 text-sm text-slate-600">{t("evidence.subtitle")}</p>
      </div>

      <div className="mt-5 flex gap-2 border-b border-slate-200">
        {(["collected", "manual"] as const).map((key) => (
          <button
            key={key}
            type="button"
            onClick={() => setTab(key)}
            className={`border-b-2 px-4 py-2 text-sm font-semibold transition ${
              tab === key
                ? "border-saffron-400 text-navy-900"
                : "border-transparent text-slate-500 hover:text-navy-800"
            }`}
          >
            {key === "collected"
              ? `${t("evidence.collectedTab")} (${collected.length})`
              : `${t("evidence.manualTab")} (${manual.length})`}
          </button>
        ))}
      </div>

      {message && (
        <div role="status" className="mt-4 rounded-lg border border-emerald-200 bg-emerald-50 px-4 py-2 text-sm text-emerald-800">
          {message}
        </div>
      )}
      {error && (
        <div role="alert" className="mt-4 rounded-lg border border-red-200 bg-red-50 px-4 py-2 text-sm text-red-800">
          {error}
        </div>
      )}

      {tab === "collected" ? (
        <div className="mt-5 space-y-3">
          {collected.length === 0 ? (
            <div className="rounded-xl border border-slate-200 bg-white p-6 text-sm text-slate-500">
              No collected evidence yet. Connect a platform plugin and run collection.
            </div>
          ) : (
            collected.map((ev) => (
              <details key={ev.id} className="rounded-xl border border-slate-200 bg-white shadow-sm">
                <summary className="flex cursor-pointer flex-wrap items-center justify-between gap-2 px-5 py-3.5 text-sm">
                  <div>
                    <span className="font-mono text-xs font-semibold text-navy-700">{ev.evidence_type}</span>
                    <span className="ml-2 font-semibold text-navy-900">{ev.resource_name}</span>
                    <span className="ml-2 font-mono text-xs text-slate-500">{ev.resource_id}</span>
                    {ev.supersedes_id && (
                      <span className="ml-2 rounded bg-navy-50 px-1.5 py-0.5 text-[10px] font-semibold text-navy-700">
                        supersedes prior
                      </span>
                    )}
                  </div>
                  <div className="flex items-center gap-3 text-xs text-slate-500">
                    <span className="rounded bg-slate-100 px-2 py-0.5 font-mono">
                      sha256:{ev.content_hash.slice(0, 12)}
                    </span>
                    <span>{new Date(ev.collected_at).toLocaleString()}</span>
                  </div>
                </summary>
                <div className="grid gap-4 border-t border-slate-100 bg-slate-50 p-4 md:grid-cols-2">
                  <div>
                    <div className="text-xs font-semibold text-navy-700">Normalized schema v{ev.schema_version}</div>
                    <pre className="mt-1 overflow-x-auto rounded bg-navy-900 p-3 text-xs text-slate-100">
                      {JSON.stringify(ev.normalized, null, 2)}
                    </pre>
                  </div>
                  <div>
                    <div className="text-xs font-semibold text-navy-700">Raw (secrets redacted)</div>
                    <pre className="mt-1 overflow-x-auto rounded bg-slate-800 p-3 text-xs text-slate-100">
                      {JSON.stringify(ev.raw, null, 2)}
                    </pre>
                  </div>
                </div>
              </details>
            ))
          )}
        </div>
      ) : (
        <div className="mt-5 grid gap-6 lg:grid-cols-3">
          {hasRole("editor") && (
            <form onSubmit={handleManualSubmit} className="space-y-3 rounded-xl border border-slate-200 bg-white p-5 shadow-sm">
              <h2 className="text-sm font-bold text-navy-900">{t("evidence.submitManual")}</h2>
              <div>
                <label htmlFor="manual-ctrl" className="block text-xs font-semibold text-navy-800">
                  Control
                </label>
                <select
                  id="manual-ctrl"
                  value={controlId}
                  onChange={(e) => setControlId(e.target.value)}
                  className="mt-1 w-full rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm"
                >
                  {controls.map((c) => (
                    <option key={c.id} value={c.control_id}>
                      {c.control_id} — {c.title}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label htmlFor="manual-title" className="block text-xs font-semibold text-navy-800">
                  Document title
                </label>
                <input
                  id="manual-title"
                  required
                  value={title}
                  onChange={(e) => setTitle(e.target.value)}
                  className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
                />
              </div>
              <div>
                <label htmlFor="manual-file" className="block text-xs font-semibold text-navy-800">
                  Upload policy file (max 10 MB: pdf, md, txt, docx, png, jpg, csv, json)
                </label>
                <input
                  ref={fileInputRef}
                  id="manual-file"
                  type="file"
                  accept=".pdf,.md,.txt,.docx,.png,.jpg,.jpeg,.csv,.json"
                  onChange={(e) => setUploadFile(e.target.files?.[0] || null)}
                  className="mt-1 w-full rounded-lg border border-slate-300 bg-white px-2 py-1.5 text-xs"
                />
              </div>
              {!uploadFile && (
                <div>
                  <label htmlFor="manual-ref" className="block text-xs font-semibold text-navy-800">
                    Or document reference / URL
                  </label>
                  <input
                    id="manual-ref"
                    required={!uploadFile}
                    value={docRef}
                    onChange={(e) => setDocRef(e.target.value)}
                    placeholder="policies/incident-response-v1.pdf"
                    className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
                  />
                </div>
              )}
              <div>
                <label htmlFor="manual-summary" className="block text-xs font-semibold text-navy-800">
                  Reviewer summary
                </label>
                <textarea
                  id="manual-summary"
                  rows={2}
                  value={summary}
                  onChange={(e) => setSummary(e.target.value)}
                  className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
                />
              </div>
              <button
                type="submit"
                disabled={!controlId}
                className="inline-flex w-full items-center justify-center gap-2 rounded-lg bg-navy-600 px-4 py-2 text-sm font-semibold text-white hover:bg-navy-700 disabled:opacity-60"
              >
                <Upload className="h-4 w-4" aria-hidden="true" />
                {uploadFile ? "Upload & evaluate" : t("evidence.submitManual")}
              </button>
            </form>
          )}
          <div className="space-y-3 lg:col-span-2">
            {manual.length === 0 ? (
              <div className="rounded-xl border border-slate-200 bg-white p-6 text-sm text-slate-500">
                No manual evidence attestations recorded yet.
              </div>
            ) : (
              manual.map((m) => (
                <div key={m.id} className="rounded-xl border border-slate-200 bg-white p-4 shadow-sm">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <span className="font-mono text-xs font-semibold text-navy-700">{m.control_id}</span>
                      <span className="ml-2 font-semibold text-navy-900">{m.title}</span>
                    </div>
                    <span className="font-mono text-[11px] text-slate-500">
                      sha256:{m.content_hash.slice(0, 12)}
                    </span>
                  </div>
                  <p className="mt-1 text-xs text-slate-600">{m.summary}</p>
                  <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
                    <span className="font-mono text-[11px] text-navy-600">
                      {m.original_filename
                        ? `${m.original_filename} (${Math.max(1, Math.round((m.size_bytes || 0) / 1024))} KB)`
                        : m.document_ref}
                    </span>
                    {m.storage_key && (
                      <button
                        type="button"
                        onClick={() => handleDownloadBlob(m)}
                        className="inline-flex items-center gap-1 rounded border border-navy-200 px-2.5 py-1 text-[11px] font-semibold text-navy-700 hover:bg-navy-50"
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
