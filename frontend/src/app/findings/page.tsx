"use client";

import React, { Suspense, useCallback, useEffect, useRef, useState } from "react";
import { currentLocale, formatDateTime } from "@/i18n/locale";
import { useSearchParams } from "next/navigation";
import { ChevronRight, RotateCcw, Search, ShieldAlert } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { FindingDrawer } from "@/components/FindingDrawer";
import { PaginationControls } from "@/components/PaginationControls";
import { SeverityBadge } from "@/components/SeverityBadge";
import { StatusBadge } from "@/components/StatusBadge";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import { clampPage, pageOffset } from "@/lib/pagination";
import type { Finding, User } from "@/lib/openapi.types";

function FindingsWorkbenchInner() {
  const searchParams = useSearchParams();
  const { hasRole } = useAuth();
  const [findings, setFindings] = useState<Finding[]>([]);
  const [total, setTotal] = useState(0);
  const [users, setUsers] = useState<User[]>([]);
  const [frameworks, setFrameworks] = useState<string[]>([]);
  const [statusFilter, setStatusFilter] = useState(searchParams.get("status") || "");
  const [severityFilter, setSeverityFilter] = useState(searchParams.get("severity") || "");
  const [frameworkFilter, setFrameworkFilter] = useState(searchParams.get("framework") || "");
  const [search, setSearch] = useState("");
  const [appliedSearch, setAppliedSearch] = useState("");
  const [sort, setSort] = useState("severity");
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const requestSeq = useRef(0);

  // Debounce search so typing does not fire a request per keystroke; the
  // search itself runs server-side across the whole dataset.
  useEffect(() => {
    const timer = setTimeout(() => {
      setAppliedSearch(search.trim());
      setPage(1);
    }, 300);
    return () => clearTimeout(timer);
  }, [search]);

  useEffect(() => {
    api.listUsers().then(setUsers).catch(() => setUsers([]));
    api
      .listFrameworks()
      .then((rows) => setFrameworks(rows.map((r) => r.framework).sort()))
      .catch(() => setFrameworks([]));
  }, []);

  const load = useCallback(async () => {
    const seq = ++requestSeq.current;
    try {
      setError(null);
      const params = new URLSearchParams();
      if (statusFilter) params.set("status", statusFilter);
      if (severityFilter) params.set("severity", severityFilter);
      if (frameworkFilter) params.set("framework", frameworkFilter);
      if (appliedSearch) params.set("search", appliedSearch);
      params.set("sort", sort);
      params.set("limit", String(pageSize));
      params.set("offset", String(pageOffset(page, pageSize)));
      const result = await api.listFindings(params);
      if (seq !== requestSeq.current) return;
      setFindings(result.items);
      setTotal(result.total);
      const clamped = clampPage(page, pageSize, result.total);
      if (clamped !== page) setPage(clamped);
    } catch (err) {
      if (seq !== requestSeq.current) return;
      setError(err instanceof Error ? err.message : t("findings.loadFailed"));
    } finally {
      if (seq === requestSeq.current) setLoading(false);
    }
  }, [statusFilter, severityFilter, frameworkFilter, appliedSearch, sort, page, pageSize]);

  useEffect(() => {
    load();
  }, [load]);

  const userById = new Map(users.map((u) => [u.id, u.full_name]));
  const hasFilters = Boolean(statusFilter || severityFilter || frameworkFilter || search.trim());

  const clearFilters = () => {
    setStatusFilter("");
    setSeverityFilter("");
    setFrameworkFilter("");
    setSearch("");
    setPage(1);
  };

  const filterChanged = (apply: () => void) => {
    apply();
    setPage(1);
  };

  return (
    <AppShell>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-2xl font-extrabold tracking-tight text-primary">
              {t("findings.title")}
            </h1>
            <span
              aria-live="polite"
              aria-label={t("findings.countLabel").replace("{count}", () => String(total))}
              className="tabular-nums rounded-full bg-surface-strong px-2.5 py-0.5 text-xs font-bold text-primary"
            >
              {total}
            </span>
          </div>
          <p className="mt-1 text-sm text-muted">{t("findings.subtitle")}</p>
        </div>
      </div>

      <div className="mt-5 flex flex-wrap items-center gap-3 rounded-2xl border border-line bg-card p-4 shadow-card">
        <div className="relative min-w-[200px] flex-1">
          <Search
            className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted"
            aria-hidden="true"
          />
          <input
            type="search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t("findings.searchPlaceholder")}
            aria-label={t("findings.searchLabel")}
            className="w-full rounded-xl border border-line-strong bg-surface-muted py-2 pl-9 pr-3 text-sm transition focus:border-navy-500 focus:bg-card"
          />
        </div>
        <select
          aria-label={t("findings.statusFilterLabel")}
          value={statusFilter}
          onChange={(e) => filterChanged(() => setStatusFilter(e.target.value))}
          className="rounded-xl border border-line-strong bg-card px-3 py-2 text-sm font-medium text-primary"
        >
          <option value="">{t("findings.allStatuses")}</option>
          <option value="pass">{t("status.pass")}</option>
          <option value="fail">{t("status.fail")}</option>
          <option value="partial">{t("status.partial")}</option>
          <option value="unknown">{t("status.unknown")}</option>
        </select>
        <select
          aria-label={t("findings.severityFilterLabel")}
          value={severityFilter}
          onChange={(e) => filterChanged(() => setSeverityFilter(e.target.value))}
          className="rounded-xl border border-line-strong bg-card px-3 py-2 text-sm font-medium text-primary"
        >
          <option value="">{t("findings.allSeverities")}</option>
          <option value="critical">{t("findings.severity.critical")}</option>
          <option value="high">{t("findings.severity.high")}</option>
          <option value="medium">{t("findings.severity.medium")}</option>
          <option value="low">{t("findings.severity.low")}</option>
        </select>
        <select
          aria-label={t("findings.frameworkFilterLabel")}
          value={frameworkFilter}
          onChange={(e) => filterChanged(() => setFrameworkFilter(e.target.value))}
          className="rounded-xl border border-line-strong bg-card px-3 py-2 text-sm font-medium text-primary"
        >
          <option value="">{t("findings.allFrameworks")}</option>
          {frameworks.map((fw) => (
            <option key={fw} value={fw}>
              {fw}
            </option>
          ))}
        </select>
        <select
          aria-label={t("findings.sortLabel")}
          value={sort}
          onChange={(e) => filterChanged(() => setSort(e.target.value))}
          className="rounded-xl border border-line-strong bg-card px-3 py-2 text-sm font-medium text-primary"
        >
          <option value="severity">{t("findings.sortSeverity")}</option>
          <option value="last_seen">{t("findings.sortLastSeen")}</option>
          <option value="first_seen">{t("findings.sortFirstSeen")}</option>
          <option value="control_id">{t("findings.sortControl")}</option>
        </select>
        {hasFilters && (
          <button
            type="button"
            onClick={clearFilters}
            className="inline-flex items-center gap-1.5 rounded-xl border border-line-strong px-3 py-2 text-xs font-semibold text-muted transition hover:bg-surface-muted"
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            {t("findings.resetFilters")}
          </button>
        )}
      </div>

      {error && (
        <div
          role="alert"
          className="mt-4 rounded-xl border border-danger-line bg-danger-soft px-4 py-3 text-sm text-danger-strong"
        >
          {error}
        </div>
      )}

      {loading ? (
        <div className="mt-5 space-y-3">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="h-16 animate-pulse rounded-2xl bg-card" />
          ))}
        </div>
      ) : findings.length === 0 ? (
        <div className="mt-5 flex flex-col items-center justify-center rounded-2xl border border-dashed border-line-strong bg-card px-6 py-12 text-center shadow-card">
          <div className="flex h-11 w-11 items-center justify-center rounded-full bg-surface-muted text-primary">
            <ShieldAlert className="h-5 w-5" aria-hidden="true" />
          </div>
          <p className="mt-3 text-sm font-medium text-muted">{t("findings.empty")}</p>
        </div>
      ) : (
        <>
          {/* One responsive list: each finding is rendered exactly once,
              as a card on small screens and a row on larger ones. */}
          <ul
            aria-label={t("findings.tableCaption")}
            className="mt-5 divide-y divide-line overflow-hidden rounded-2xl border border-line bg-card shadow-card"
          >
            {findings.map((f) => (
              <li key={f.id}>
                <button
                  type="button"
                  onClick={() => setSelectedId(f.id)}
                  aria-label={t("findings.viewDetailsLabel").replace(
                    /\{(controlId|title|resource)\}/g,
                    (_, name: string) => {
                      const values: Record<string, string> = {
                        controlId: String(f.control_id),
                        title: String(f.control_title),
                        resource: String(f.resource_id),
                      };
                      return values[name];
                    }
                  )}
                  className="grid w-full grid-cols-1 gap-2 px-4 py-3.5 text-left transition hover:bg-surface-muted/50 md:grid-cols-[minmax(0,2fr)_minmax(0,1.2fr)_auto_minmax(0,1fr)_auto_auto] md:items-center md:gap-4"
                >
                  <span className="min-w-0">
                    <span className="block font-mono text-xs font-bold text-primary">
                      {f.control_id} · {f.framework}
                    </span>
                    <span className="mt-0.5 block text-sm font-semibold text-primary">
                      {f.control_title}
                    </span>
                  </span>
                  <code className="min-w-0 truncate rounded bg-surface-muted px-2 py-0.5 font-mono text-xs text-primary">
                    {f.resource_id}
                  </code>
                  <span className="flex items-center gap-2">
                    <StatusBadge status={f.status} />
                    <SeverityBadge severity={f.severity} />
                  </span>
                  <span className="text-xs font-medium text-primary">
                    {f.owner_user_id
                      ? userById.get(f.owner_user_id) || t("findings.assigned")
                      : t("commonControls.unassigned")}
                  </span>
                  <span className="tabular-nums text-xs text-muted">
                    {formatDateTime(currentLocale(), f.last_seen)}
                  </span>
                  <ChevronRight className="hidden h-4 w-4 text-muted md:block" aria-hidden="true" />
                </button>
              </li>
            ))}
          </ul>
          <PaginationControls
            page={page}
            pageSize={pageSize}
            total={total}
            onPageChange={setPage}
            onPageSizeChange={(size) => {
              setPageSize(size);
              setPage(1);
            }}
          />
        </>
      )}

      {selectedId && (
        <FindingDrawer
          findingId={selectedId}
          users={users}
          canEdit={hasRole("editor")}
          onClose={() => setSelectedId(null)}
          onUpdated={load}
        />
      )}
    </AppShell>
  );
}

export default function FindingsPage() {
  return (
    <Suspense
      fallback={
        <AppShell>
          <div className="h-24 animate-pulse rounded-2xl bg-card" />
        </AppShell>
      }
    >
      <FindingsWorkbenchInner />
    </Suspense>
  );
}
