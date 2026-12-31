"use client";

import React, { useCallback, useEffect, useRef, useState } from "react";
import { currentLocale, formatDateTime } from "@/i18n/locale";
import { CheckCircle2, ChevronDown, Download, FileCheck2, Search, Upload } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { CopyChip } from "@/components/CopyChip";
import { PaginationControls } from "@/components/PaginationControls";
import { clampPage, pageOffset } from "@/lib/pagination";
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
  const [collectedTotal, setCollectedTotal] = useState(0);
  const [collectedPage, setCollectedPage] = useState(1);
  const [manual, setManual] = useState<ManualEvidence[]>([]);
  const [manualTotal, setManualTotal] = useState(0);
  const [manualPage, setManualPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);
  const [search, setSearch] = useState("");
  const [appliedSearch, setAppliedSearch] = useState("");
  const [controls, setControls] = useState<Control[]>([]);
  const [controlSearch, setControlSearch] = useState("");
  const [controlId, setControlId] = useState("");
  const [title, setTitle] = useState("");
  const [docRef, setDocRef] = useState("");
  const [summary, setSummary] = useState("");
  const [expiresAt, setExpiresAt] = useState("");
  const [uploadFile, setUploadFile] = useState<File | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const collectedParams = new URLSearchParams({
        limit: String(pageSize),
        offset: String(pageOffset(collectedPage, pageSize)),
      });
      const manualParams = new URLSearchParams({
        limit: String(pageSize),
        offset: String(pageOffset(manualPage, pageSize)),
      });
      if (appliedSearch) {
        collectedParams.set("search", appliedSearch);
        manualParams.set("search", appliedSearch);
      }
      const [c, m] = await Promise.all([
        api.listEvidence(collectedParams),
        api.listManualEvidence(manualParams),
      ]);
      setCollected(c.items);
      setCollectedTotal(c.total);
      setManual(m.items);
      setManualTotal(m.total);
      const clampedCollected = clampPage(collectedPage, pageSize, c.total);
      if (clampedCollected !== collectedPage) setCollectedPage(clampedCollected);
      const clampedManual = clampPage(manualPage, pageSize, m.total);
      if (clampedManual !== manualPage) setManualPage(clampedManual);
    } catch (err) {
      setError(err instanceof Error ? err.message : t("evidence.loadFailed"));
    }
  }, [appliedSearch, collectedPage, manualPage, pageSize]);

  useEffect(() => {
    load();
  }, [load]);

  // Debounce evidence search; it runs server-side before paging, so
  // older matching evidence stays reachable.
  useEffect(() => {
    const timer = setTimeout(() => {
      setAppliedSearch(search.trim());
      setCollectedPage(1);
      setManualPage(1);
    }, 300);
    return () => clearTimeout(timer);
  }, [search]);

  // The manual-evidence control picker searches server-side instead of
  // downloading every control into a dropdown.
  useEffect(() => {
    const timer = setTimeout(() => {
      const params = new URLSearchParams({ limit: "50", offset: "0" });
      if (controlSearch.trim()) params.set("search", controlSearch.trim());
      api
        .listControls(params)
        .then((result) => {
          setControls(result.items);
          setControlId((current) => {
            if (current && result.items.some((x) => x.control_id === current)) return current;
            const preferred =
              result.items.find((x) => x.manual_evidence !== null) || result.items[0];
            return preferred ? preferred.control_id : current;
          });
        })
        .catch(() => setControls([]));
    }, 300);
    return () => clearTimeout(timer);
  }, [controlSearch]);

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
        setMessage(t("evidence.uploadedNotice").replace(/\{(filename|controlId)\}/g, (_, name: string) => {
          const values: Record<string, string> = {
            filename: String(uploadedName),
            controlId: String(controlId),
          };
          return values[name];
        }));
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
        setMessage(t("evidence.recordedNotice").replace("{controlId}", () => String(controlId)));
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : t("evidence.recordFailed"));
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
      setError(err instanceof Error ? err.message : t("exports.downloadFailed"));
    }
  };

  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});
  const toggleExpanded = (id: string) =>
    setExpandedIds((prev) => ({ ...prev, [id]: !prev[id] }));

  return (
    <AppShell>
      <div>
        <h1 className="text-2xl font-extrabold tracking-tight text-primary">
          {t("evidence.title")}
        </h1>
        <p className="mt-1 text-sm text-muted">{t("evidence.subtitle")}</p>
      </div>

      <div
        role="tablist"
        aria-label={t("evidence.viewsLabel")}
        className="mt-5 inline-flex rounded-xl border border-line bg-card p-1 shadow-2xs"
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
                ? "bg-action text-action-text shadow-sm"
                : "text-muted hover:text-primary"
            }`}
          >
            {key === "collected"
              ? `${t("evidence.collectedTab")} (${collectedTotal})`
              : `${t("evidence.manualTab")} (${manualTotal})`}
          </button>
        ))}
      </div>

      <div className="relative mt-4 max-w-md">
        <Search
          className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted"
          aria-hidden="true"
        />
        <input
          type="search"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          placeholder={
            tab === "collected"
              ? t("evidence.searchPlaceholder")
              : t("evidence.manualSearchPlaceholder")
          }
          aria-label={t("evidence.searchLabel")}
          className="w-full rounded-xl border border-line-strong bg-card py-2 pl-9 pr-3 text-sm transition focus:border-navy-500"
        />
      </div>

      {message && (
        <div
          role="status"
          className="mt-4 flex items-center gap-2 rounded-xl border border-success-line bg-success-soft px-4 py-3 text-sm font-medium text-success-strong"
        >
          <CheckCircle2 className="h-4 w-4 shrink-0 text-success-strong" aria-hidden="true" />
          <span>{message}</span>
        </div>
      )}
      {error && (
        <div role="alert" className="mt-4 rounded-xl border border-danger-line bg-danger-soft px-4 py-3 text-sm text-danger-strong">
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
            <div className="flex flex-col items-center rounded-2xl border border-dashed border-line-strong bg-card p-10 text-center shadow-card">
              <FileCheck2 className="h-8 w-8 text-faint" aria-hidden="true" />
              <p className="mt-2 text-sm text-muted">
                {t("evidence.noCollected")}
              </p>
            </div>
          ) : (
            collected.map((ev) => {
              const isOpen = Boolean(expandedIds[ev.id]);
              return (
                <div
                  key={ev.id}
                  className="overflow-hidden rounded-2xl border border-line bg-card shadow-card transition hover:border-line"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 px-5 py-3.5 text-sm">
                    <button
                      type="button"
                      onClick={() => toggleExpanded(ev.id)}
                      aria-expanded={isOpen}
                      className="flex min-w-0 flex-1 flex-wrap items-center gap-2 text-left"
                    >
                      <span className="rounded bg-surface-muted px-2 py-0.5 font-mono text-xs font-bold text-primary">
                        {ev.evidence_type}
                      </span>
                      <span className="font-bold text-primary">{ev.resource_name}</span>
                      <code className="font-mono text-xs text-muted">{ev.resource_id}</code>
                      {ev.supersedes_id && (
                        <span className="rounded bg-accent-soft px-1.5 py-0.5 text-[10px] font-bold text-accent-strong">
                          {t("evidence.supersedesPrior")}
                        </span>
                      )}
                    </button>
                    <div className="flex shrink-0 flex-wrap items-center gap-3 text-xs text-muted">
                      <CopyChip
                        value={ev.content_hash}
                        display={ev.content_hash.slice(0, 12)}
                        prefix="sha256:"
                      />
                      <span className="tabular-nums">{formatDateTime(currentLocale(), ev.collected_at)}</span>
                      <span
                        onClick={() => toggleExpanded(ev.id)}
                        aria-hidden="true"
                        className="cursor-pointer rounded p-1 text-muted hover:bg-surface-muted hover:text-primary"
                      >
                        <ChevronDown
                          className={`h-4 w-4 transition ${isOpen ? "rotate-180" : ""}`}
                          aria-hidden="true"
                        />
                      </span>
                    </div>
                  </div>
                  {isOpen && (
                    <div className="grid gap-4 border-t border-line bg-surface-muted p-4 md:grid-cols-2">
                      <div>
                        <div className="text-[11px] font-bold uppercase tracking-wider text-primary">
                          {t("evidence.normalizedSchemaPrefix")}{ev.schema_version}
                        </div>
                        <pre className="mt-1.5 overflow-x-auto rounded-xl bg-navy-950 p-3.5 font-mono text-xs text-navy-100">
                          {JSON.stringify(ev.normalized, null, 2)}
                        </pre>
                      </div>
                      <div>
                        <div className="text-[11px] font-bold uppercase tracking-wider text-primary">
                          {t("evidence.rawRedacted")}
                        </div>
                        <pre className="mt-1.5 overflow-x-auto rounded-xl bg-navy-950 p-3.5 font-mono text-xs text-navy-100">
                          {JSON.stringify(ev.raw, null, 2)}
                        </pre>
                      </div>
                    </div>
                  )}
                </div>
              );
            })
          )}
          <PaginationControls
            page={collectedPage}
            pageSize={pageSize}
            total={collectedTotal}
            onPageChange={setCollectedPage}
            onPageSizeChange={(size) => {
              setPageSize(size);
              setCollectedPage(1);
              setManualPage(1);
            }}
          />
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
              className="space-y-3.5 rounded-2xl border border-line bg-card p-5 shadow-card"
            >
              <h2 className="text-sm font-bold text-primary">{t("evidence.submitManual")}</h2>
              <div>
                <label htmlFor="manual-ctrl" className="block text-xs font-bold text-primary">
                  {t("findings.control")}
                </label>
                <input
                  type="search"
                  value={controlSearch}
                  onChange={(e) => setControlSearch(e.target.value)}
                  placeholder={t("controls.controlSearchPlaceholder")}
                  aria-label={t("controls.controlSearchLabel")}
                  className="mb-2 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-2 text-sm focus:bg-card"
                />
                <select
                  id="manual-ctrl"
                  value={controlId}
                  onChange={(e) => setControlId(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-line-strong bg-card px-3 py-2 text-sm"
                >
                  {controls.map((c) => (
                    <option key={c.id} value={c.control_id}>
                      {c.control_id} — {c.title}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label htmlFor="manual-title" className="block text-xs font-bold text-primary">
                  {t("evidence.documentTitle")}
                </label>
                <input
                  id="manual-title"
                  required
                  placeholder={t("evidence.documentTitlePlaceholder")}
                  value={title}
                  onChange={(e) => setTitle(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-2 text-sm focus:bg-card"
                />
              </div>
              <div>
                <label htmlFor="manual-file" className="block text-xs font-bold text-primary">
                  {t("evidence.uploadFileLabel")}
                </label>
                <input
                  ref={fileInputRef}
                  id="manual-file"
                  type="file"
                  accept=".pdf,.md,.txt,.docx,.png,.jpg,.jpeg,.csv,.json"
                  onChange={(e) => setUploadFile(e.target.files?.[0] || null)}
                  className="mt-1 w-full rounded-xl border border-dashed border-line bg-surface-muted/40 px-3 py-2 text-xs file:mr-3 file:rounded-lg file:border-0 file:bg-action file:px-2.5 file:py-1 file:text-xs file:font-semibold file:text-action-text hover:file:bg-action-hover"
                />
              </div>
              {!uploadFile && (
                <div>
                  <label htmlFor="manual-ref" className="block text-xs font-bold text-primary">
                    {t("evidence.documentReference")}
                  </label>
                  <input
                    id="manual-ref"
                    required={!uploadFile}
                    value={docRef}
                    onChange={(e) => setDocRef(e.target.value)}
                    placeholder="policies/incident-response-v1.pdf"
                    className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-2 text-sm focus:bg-card"
                  />
                </div>
              )}
              <div>
                <label htmlFor="manual-summary" className="block text-xs font-bold text-primary">
                  {t("evidence.reviewerSummary")}
                </label>
                <textarea
                  id="manual-summary"
                  rows={2}
                  placeholder={t("evidence.reviewerSummaryPlaceholder")}
                  value={summary}
                  onChange={(e) => setSummary(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-2 text-sm focus:bg-card"
                />
              </div>
              <div>
                <label htmlFor="manual-expiry" className="block text-xs font-bold text-primary">
                  {t("evidence.reviewExpiry")}
                </label>
                <input
                  id="manual-expiry"
                  type="date"
                  value={expiresAt}
                  onChange={(e) => setExpiresAt(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-2 text-sm focus:bg-card"
                />
              </div>
              <button
                type="submit"
                disabled={!controlId}
                className="inline-flex w-full items-center justify-center gap-2 rounded-xl bg-action px-4 py-2.5 text-sm font-semibold text-action-text shadow-sm transition hover:bg-action-hover disabled:opacity-60"
              >
                <Upload className="h-4 w-4" aria-hidden="true" />
                {uploadFile ? t("evidence.uploadEvaluate") : t("evidence.submitManual")}
              </button>
            </form>
          )}
          <div className="space-y-3 lg:col-span-2">
            {manual.length === 0 ? (
              <div className="rounded-2xl border border-dashed border-line-strong bg-card p-8 text-center text-sm text-muted">
                {t("evidence.noManual")}
              </div>
            ) : (
              manual.map((m) => (
                <div key={m.id} className="rounded-2xl border border-line bg-card p-4 shadow-card">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <span className="rounded bg-surface-muted px-2 py-0.5 font-mono text-xs font-bold text-primary">
                        {m.control_id}
                      </span>
                      <span className="ml-2 font-bold text-primary">{m.title}</span>
                    </div>
                    <CopyChip value={m.content_hash} display={m.content_hash.slice(0, 12)} prefix="sha256:" />
                  </div>
                  {m.summary && <p className="mt-2 text-xs leading-relaxed text-muted">{m.summary}</p>}
                  <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-mono text-[11px] text-primary">
                        {m.original_filename
                          ? `${m.original_filename} (${Math.max(1, Math.round((m.size_bytes || 0) / 1024))} KB)`
                          : m.document_ref}
                      </span>
                      {m.expires_at && (
                        <span className="tabular-nums rounded bg-accent-soft px-2 py-0.5 text-[10px] font-semibold text-accent-strong">
                          {t("evidence.expires")} {formatDateTime(currentLocale(), m.expires_at)}
                        </span>
                      )}
                    </div>
                    {m.storage_key && (
                      <button
                        type="button"
                        onClick={() => handleDownloadBlob(m)}
                        aria-label={t("evidence.downloadLabel").replace("{filename}", () => String(m.original_filename || m.title))}
                        className="inline-flex items-center gap-1 rounded-lg border border-line bg-surface-muted px-2.5 py-1 text-[11px] font-semibold text-primary transition hover:bg-surface-strong"
                      >
                        <Download className="h-3 w-3" aria-hidden="true" />
                        {t("exports.download")}
                      </button>
                    )}
                  </div>
                </div>
              ))
            )}
            <PaginationControls
              page={manualPage}
              pageSize={pageSize}
              total={manualTotal}
              onPageChange={setManualPage}
              onPageSizeChange={(size) => {
                setPageSize(size);
                setCollectedPage(1);
                setManualPage(1);
              }}
            />
          </div>
        </div>
      )}
    </AppShell>
  );
}
