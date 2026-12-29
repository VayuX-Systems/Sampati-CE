"use client";

import React, { useEffect, useState } from "react";
import { currentLocale, formatDateTime } from "@/i18n/locale";
import { CheckCircle2, RefreshCw, Sparkles, X } from "lucide-react";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import type { ExplainFindingResponse, FindingDetail, User } from "@/lib/openapi.types";
import { useDialogFocus } from "@/lib/use-dialog-focus";
import { CopyChip } from "./CopyChip";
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
  const [busyAction, setBusyAction] = useState<"save" | "recheck" | "ai" | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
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
    setNotice(null);
  }, [findingId]);

  const drawerRef = useDialogFocus(true, onClose);

  const handleSaveTriage = async () => {
    setBusyAction("save");
    setError(null);
    setNotice(null);
    try {
      await api.updateFinding(findingId, {
        owner_user_id: ownerId || null,
        triage_note: note,
      });
      await load();
      onUpdated();
      setNotice("Triage owner and note saved.");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to save triage");
    } finally {
      setBusyAction(null);
    }
  };

  const handleRecheck = async () => {
    setBusyAction("recheck");
    setError(null);
    setNotice(null);
    try {
      const refreshed = await api.recheckFinding(findingId);
      setDetail(refreshed);
      onUpdated();
      setNotice(
        `Deterministic check completed at ${new Date(refreshed.last_seen).toLocaleTimeString()} — current status: ${refreshed.status.toUpperCase()}.`
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "Re-check failed");
    } finally {
      setBusyAction(null);
    }
  };

  const handleExplain = async () => {
    setBusyAction("ai");
    setError(null);
    try {
      const resp = await api.explainFinding(findingId);
      setAiResult(resp);
    } catch (err) {
      setError(err instanceof Error ? err.message : "AI explanation failed");
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <div
      ref={drawerRef}
      tabIndex={-1}
      className="fixed inset-0 z-40 flex justify-end bg-navy-950/50 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-labelledby="finding-drawer-title"
    >
      <div className="flex h-full w-full max-w-2xl flex-col bg-white shadow-2xl">
        <div className="flex items-start justify-between gap-3 border-b border-slate-200 bg-slate-50/70 px-6 py-4">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <span className="rounded bg-navy-100 px-2 py-0.5 font-mono text-xs font-bold text-navy-800">
                {detail?.control_id}
              </span>
              {detail && <StatusBadge status={detail.status} />}
              {detail && <SeverityBadge severity={detail.severity} />}
            </div>
            <h2
              id="finding-drawer-title"
              className="mt-1.5 text-lg font-extrabold tracking-tight text-navy-900"
            >
              {detail?.control_title || "Finding details — Loading..."}
            </h2>
            {detail && (
              <div className="mt-1 flex flex-wrap items-center gap-2 text-xs text-slate-500">
                <span>
                  {detail.framework} v{detail.framework_version}
                </span>
                <span>·</span>
                <CopyChip value={detail.resource_id} prefix="res:" />
              </div>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close finding details"
            className="rounded-xl p-1.5 text-slate-500 transition hover:bg-slate-200/70 hover:text-navy-900"
          >
            <X className="h-5 w-5" aria-hidden="true" />
          </button>
        </div>

        <div className="flex-1 space-y-6 overflow-y-auto px-6 py-5">
          {notice && (
            <div
              role="status"
              className="flex items-center gap-2 rounded-xl border border-emerald-200 bg-emerald-50 px-3.5 py-2.5 text-xs font-semibold text-emerald-800"
            >
              <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600" aria-hidden="true" />
              <span>{notice}</span>
            </div>
          )}

          {error && (
            <div
              role="alert"
              className="rounded-xl border border-rose-200 bg-rose-50 px-3.5 py-2.5 text-xs font-medium text-rose-800"
            >
              {error}
            </div>
          )}

          {detail && (
            <>
              <section className="space-y-4 rounded-2xl border border-slate-200 bg-slate-50/50 p-4">
                <div>
                  <h3 className="text-[11px] font-bold uppercase tracking-wider text-slate-500">
                    Evaluation reason
                  </h3>
                  <p className="mt-1 text-sm leading-relaxed text-navy-900">{detail.reason}</p>
                </div>
                <div className="border-t border-slate-200/80 pt-3">
                  <h3 className="text-[11px] font-bold uppercase tracking-wider text-slate-500">
                    Remediation guidance
                  </h3>
                  <p className="mt-1 text-sm leading-relaxed text-slate-700">{detail.remediation}</p>
                </div>
              </section>

              <section className="rounded-2xl border border-saffron-200 bg-saffron-50/60 p-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-xs font-bold text-saffron-700">
                    <Sparkles className="h-4 w-4" aria-hidden="true" />
                    <span>{t("findings.explainWithAi")}</span>
                  </div>
                  <div className="flex flex-wrap gap-2">
                    {canEdit && (
                      <button
                        type="button"
                        disabled={busyAction !== null}
                        onClick={handleRecheck}
                        className="inline-flex items-center gap-1.5 rounded-xl border border-navy-200 bg-white px-3 py-1.5 text-xs font-semibold text-navy-700 shadow-2xs transition hover:bg-navy-50 disabled:opacity-60"
                      >
                        <RefreshCw
                          className={`h-3.5 w-3.5 ${busyAction === "recheck" ? "animate-spin" : ""}`}
                          aria-hidden="true"
                        />
                        {t("findings.recheck")}
                      </button>
                    )}
                    <button
                      type="button"
                      disabled={busyAction !== null}
                      onClick={handleExplain}
                      className="rounded-xl bg-navy-600 px-3 py-1.5 text-xs font-semibold text-white shadow-2xs transition hover:bg-navy-700 disabled:opacity-60"
                    >
                      {busyAction === "ai" ? "Explaining..." : "Generate explanation"}
                    </button>
                  </div>
                </div>
                <p className="mt-2 text-[11px] text-saffron-700">{t("findings.aiBanner")}</p>
                {aiResult && (
                  <div
                    aria-live="polite"
                    className="mt-3 rounded-xl border border-saffron-200 bg-white p-3.5 text-xs leading-relaxed text-slate-800 whitespace-pre-wrap"
                  >
                    <div className="mb-1.5 flex flex-wrap items-center gap-2 text-[11px] font-semibold text-navy-700">
                      <span className="rounded bg-navy-50 px-1.5 py-0.5 font-mono">
                        Mode: {aiResult.mode}
                      </span>
                      <span className="rounded bg-slate-100 px-1.5 py-0.5 font-mono">
                        Provider: {aiResult.provider}
                      </span>
                      <span>PII redacted: {JSON.stringify(aiResult.pii_redacted_counts)}</span>
                    </div>
                    {aiResult.explanation}
                  </div>
                )}
              </section>

              {canEdit && (
                <section className="rounded-2xl border border-slate-200 bg-white p-4">
                  <h3 className="text-[11px] font-bold uppercase tracking-wider text-slate-500">
                    Assignment & triage
                  </h3>
                  <div className="mt-3 space-y-3">
                    <div>
                      <label htmlFor="finding-owner" className="block text-xs font-semibold text-navy-800">
                        Owner
                      </label>
                      <select
                        id="finding-owner"
                        value={ownerId}
                        onChange={(e) => setOwnerId(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-300 bg-white px-3 py-2 text-sm"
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
                      <label htmlFor="finding-note" className="block text-xs font-semibold text-navy-800">
                        Triage note
                      </label>
                      <textarea
                        id="finding-note"
                        rows={2}
                        value={note}
                        placeholder="Add remediation ticket link or audit rationale..."
                        onChange={(e) => setNote(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-300 px-3 py-2 text-sm"
                      />
                    </div>
                    <button
                      type="button"
                      disabled={busyAction !== null}
                      onClick={handleSaveTriage}
                      className="rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-navy-700 disabled:opacity-60"
                    >
                      {busyAction === "save" ? "Saving..." : t("findings.saveTriage")}
                    </button>
                  </div>
                </section>
              )}

              <section>
                <h3 className="text-[11px] font-bold uppercase tracking-wider text-slate-500">
                  {t("findings.citations")}
                </h3>
                {detail.citations.length === 0 ? (
                  <p className="mt-1.5 text-xs text-slate-500">No citations attached.</p>
                ) : (
                  <ul className="mt-2 space-y-2">
                    {detail.citations.map((c, idx) => (
                      <li key={idx} className="rounded-xl border border-slate-200 bg-slate-50 p-3 text-xs">
                        <div className="font-bold text-navy-900">
                          {c.source} — {c.clause}
                        </div>
                        {c.excerpt && <p className="mt-1 leading-relaxed text-slate-600">{c.excerpt}</p>}
                      </li>
                    ))}
                  </ul>
                )}
              </section>

              <section>
                <h3 className="text-[11px] font-bold uppercase tracking-wider text-slate-500">
                  {t("findings.evidenceTrail")} ({detail.evidence.length})
                </h3>
                {detail.evidence.length === 0 ? (
                  <p className="mt-1.5 text-xs text-slate-500">
                    Evidence IDs: {detail.evidence_ids.length ? detail.evidence_ids.join(", ") : "none"}
                  </p>
                ) : (
                  <div className="mt-2 space-y-2">
                    {detail.evidence.map((ev) => (
                      <details key={ev.id} className="rounded-xl border border-slate-200 bg-white">
                        <summary className="flex cursor-pointer flex-wrap items-center justify-between gap-2 px-3.5 py-2.5 text-xs font-semibold text-navy-800">
                          <span>
                            {ev.evidence_type} · {ev.resource_name} ({ev.collection_status})
                          </span>
                          <CopyChip value={ev.content_hash} display={ev.content_hash.slice(0, 12)} prefix="sha256:" />
                        </summary>
                        <div className="border-t border-slate-100 bg-slate-50 p-3">
                          <div className="text-[11px] font-semibold text-slate-600">Normalized payload</div>
                          <pre className="mt-1 overflow-x-auto rounded-lg bg-navy-950 p-3 font-mono text-[11px] text-slate-100">
                            {JSON.stringify(ev.normalized, null, 2)}
                          </pre>
                        </div>
                      </details>
                    ))}
                  </div>
                )}
              </section>

              <section>
                <h3 className="text-[11px] font-bold uppercase tracking-wider text-slate-500">
                  {t("findings.history")}
                </h3>
                <ol className="mt-2 space-y-2.5 border-l-2 border-navy-100 pl-4">
                  {detail.history.map((h) => (
                    <li key={h.id} className="relative rounded-xl border border-slate-200 bg-white px-3.5 py-2.5 text-xs">
                      <span
                        className="absolute -left-[21px] top-3.5 h-2.5 w-2.5 rounded-full border-2 border-white bg-navy-500"
                        aria-hidden="true"
                      />
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="font-bold text-navy-900">
                          {h.previous_status
                            ? `${h.previous_status.toUpperCase()} → ${h.new_status.toUpperCase()}`
                            : `INITIAL: ${h.new_status.toUpperCase()}`}
                        </span>
                        <span className="tabular-nums text-[11px] text-slate-500">
                          {formatDateTime(currentLocale(), h.created_at)}
                        </span>
                      </div>
                      <p className="mt-1 leading-relaxed text-slate-600">{h.reason}</p>
                    </li>
                  ))}
                </ol>
              </section>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
