"use client";

import React, { useEffect, useState } from "react";
import { RefreshCw, Sparkles, X } from "lucide-react";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import type { ExplainFindingResponse, FindingDetail, User } from "@/lib/openapi.types";
import { SeverityBadge } from "./SeverityBadge";
import { StatusBadge } from "./StatusBadge";

interface FindingDrawerProps {
  findingId: string;
  users: User[];
  canEdit: boolean;
  onClose: () => void;
  onUpdated: () => void;
}

export function FindingDrawer({
  findingId,
  users,
  canEdit,
  onClose,
  onUpdated,
}: FindingDrawerProps) {
  const [detail, setDetail] = useState<FindingDetail | null>(null);
  const [ownerId, setOwnerId] = useState<string>("");
  const [note, setNote] = useState<string>("");
  const [aiResult, setAiResult] = useState<ExplainFindingResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      const data = await api.getFinding(findingId);
      setDetail(data);
      setOwnerId(data.owner_user_id || "");
      setNote(data.triage_note || "");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load finding");
    }
  };

  useEffect(() => {
    load();
    setAiResult(null);
  }, [findingId]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const handleSaveTriage = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.updateFinding(findingId, {
        owner_user_id: ownerId || "",
        triage_note: note,
      });
      await load();
      onUpdated();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to save triage");
    } finally {
      setBusy(false);
    }
  };

  const handleRecheck = async () => {
    setBusy(true);
    setError(null);
    try {
      const refreshed = await api.recheckFinding(findingId);
      setDetail(refreshed);
      onUpdated();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Re-check failed");
    } finally {
      setBusy(false);
    }
  };

  const handleExplain = async () => {
    setBusy(true);
    setError(null);
    try {
      const resp = await api.explainFinding(findingId);
      setAiResult(resp);
    } catch (err) {
      setError(err instanceof Error ? err.message : "AI explanation failed");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-40 flex justify-end bg-navy-900/40"
      role="dialog"
      aria-modal="true"
      aria-label="Finding details"
    >
      <div className="flex h-full w-full max-w-2xl flex-col bg-white shadow-2xl">
        <div className="flex items-start justify-between border-b border-slate-200 px-6 py-4">
          <div>
            <div className="flex items-center gap-2">
              <span className="font-mono text-xs font-semibold text-navy-600">
                {detail?.control_id}
              </span>
              {detail && <StatusBadge status={detail.status} />}
              {detail && <SeverityBadge severity={detail.severity} />}
            </div>
            <h2 className="mt-1 text-lg font-bold text-navy-900">
              {detail?.control_title || "Loading..."}
            </h2>
            <p className="text-xs text-slate-500">
              {detail?.framework} {detail?.framework_version} · Resource:{" "}
              <code className="font-mono">{detail?.resource_id}</code>
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close finding details"
            className="rounded-lg p-1.5 text-slate-500 hover:bg-slate-100 hover:text-navy-900"
          >
            <X className="h-5 w-5" />
          </button>
        </div>

        <div className="flex-1 space-y-6 overflow-y-auto px-6 py-5">
          {error && (
            <div role="alert" className="rounded-lg border border-red-200 bg-red-50 p-3 text-xs text-red-800">
              {error}
            </div>
          )}

          {detail && (
            <>
              <section>
                <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-500">
                  Evaluation reason
                </h3>
                <p className="mt-1 text-sm text-navy-900">{detail.reason}</p>
                <h3 className="mt-4 text-xs font-semibold uppercase tracking-wider text-slate-500">
                  Remediation guidance
                </h3>
                <p className="mt-1 text-sm text-slate-700">{detail.remediation}</p>
              </section>

              <section className="rounded-lg border border-saffron-200 bg-saffron-50/60 p-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-xs font-semibold text-saffron-700">
                    <Sparkles className="h-4 w-4" aria-hidden="true" />
                    <span>{t("findings.explainWithAi")}</span>
                  </div>
                  <div className="flex gap-2">
                    {canEdit && (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={handleRecheck}
                        className="inline-flex items-center gap-1.5 rounded-lg border border-navy-200 bg-white px-3 py-1.5 text-xs font-semibold text-navy-700 hover:bg-navy-50"
                      >
                        <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                        {t("findings.recheck")}
                      </button>
                    )}
                    <button
                      type="button"
                      disabled={busy}
                      onClick={handleExplain}
                      className="rounded-lg bg-navy-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-navy-700"
                    >
                      Generate explanation
                    </button>
                  </div>
                </div>
                <p className="mt-2 text-[11px] text-saffron-700">{t("findings.aiBanner")}</p>
                {aiResult && (
                  <div className="mt-3 rounded border border-saffron-200 bg-white p-3 text-xs text-slate-800 whitespace-pre-wrap">
                    <div className="mb-1 text-[11px] font-semibold text-navy-600">
                      Mode: {aiResult.mode} · Provider: {aiResult.provider}
                    </div>
                    {aiResult.explanation}
                  </div>
                )}
              </section>

              {canEdit && (
                <section className="rounded-lg border border-slate-200 p-4">
                  <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-500">
                    Assignment & triage
                  </h3>
                  <div className="mt-3 space-y-3">
                    <div>
                      <label htmlFor="finding-owner" className="block text-xs font-medium text-navy-800">
                        Owner
                      </label>
                      <select
                        id="finding-owner"
                        value={ownerId}
                        onChange={(e) => setOwnerId(e.target.value)}
                        className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
                      >
                        <option value="">Unassigned</option>
                        {users.map((u) => (
                          <option key={u.id} value={u.id}>
                            {u.full_name} ({u.email})
                          </option>
                        ))}
                      </select>
                    </div>
                    <div>
                      <label htmlFor="finding-note" className="block text-xs font-medium text-navy-800">
                        Triage note
                      </label>
                      <textarea
                        id="finding-note"
                        rows={2}
                        value={note}
                        onChange={(e) => setNote(e.target.value)}
                        className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
                      />
                    </div>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={handleSaveTriage}
                      className="rounded-lg bg-navy-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-navy-700"
                    >
                      {t("findings.saveTriage")}
                    </button>
                  </div>
                </section>
              )}

              <section>
                <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-500">
                  {t("findings.citations")}
                </h3>
                {detail.citations.length === 0 ? (
                  <p className="mt-1 text-xs text-slate-500">No citations attached.</p>
                ) : (
                  <ul className="mt-2 space-y-2">
                    {detail.citations.map((c, idx) => (
                      <li key={idx} className="rounded-lg border border-slate-200 bg-slate-50 p-3 text-xs">
                        <div className="font-semibold text-navy-800">
                          {c.source} — {c.clause}
                        </div>
                        {c.excerpt && <p className="mt-1 text-slate-600">{c.excerpt}</p>}
                      </li>
                    ))}
                  </ul>
                )}
              </section>

              <section>
                <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-500">
                  {t("findings.evidenceTrail")} ({detail.evidence.length})
                </h3>
                {detail.evidence.length === 0 ? (
                  <p className="mt-1 text-xs text-slate-500">
                    Evidence IDs: {detail.evidence_ids.length ? detail.evidence_ids.join(", ") : "none"}
                  </p>
                ) : (
                  <div className="mt-2 space-y-2">
                    {detail.evidence.map((ev) => (
                      <details key={ev.id} className="rounded-lg border border-slate-200 bg-white">
                        <summary className="cursor-pointer px-3 py-2 text-xs font-semibold text-navy-800">
                          {ev.evidence_type} · {ev.resource_name} ({ev.collection_status})
                          <span className="ml-2 font-mono text-[10px] font-normal text-slate-500">
                            sha256:{ev.content_hash.slice(0, 12)}
                          </span>
                        </summary>
                        <div className="border-t border-slate-100 bg-slate-50 p-3">
                          <div className="text-[11px] font-semibold text-slate-600">Normalized</div>
                          <pre className="mt-1 overflow-x-auto rounded bg-navy-900 p-2 text-[11px] text-slate-100">
                            {JSON.stringify(ev.normalized, null, 2)}
                          </pre>
                        </div>
                      </details>
                    ))}
                  </div>
                )}
              </section>

              <section>
                <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-500">
                  {t("findings.history")}
                </h3>
                <ul className="mt-2 space-y-2">
                  {detail.history.map((h) => (
                    <li key={h.id} className="rounded-lg border border-slate-200 px-3 py-2 text-xs">
                      <div className="flex items-center justify-between">
                        <span className="font-semibold text-navy-800">
                          {h.previous_status ? `${h.previous_status} → ${h.new_status}` : `Initial: ${h.new_status}`}
                        </span>
                        <span className="text-[11px] text-slate-500">
                          {new Date(h.created_at).toLocaleString()}
                        </span>
                      </div>
                      <p className="mt-0.5 text-slate-600">{h.reason}</p>
                    </li>
                  ))}
                </ul>
              </section>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
