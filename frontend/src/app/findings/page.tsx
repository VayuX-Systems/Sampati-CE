"use client";

import React, { Suspense, useEffect, useState } from "react";
import { currentLocale, formatDateTime } from "@/i18n/locale";
import { useSearchParams } from "next/navigation";
import { ChevronRight, RotateCcw, Search, ShieldAlert } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { FindingDrawer } from "@/components/FindingDrawer";
import { SeverityBadge } from "@/components/SeverityBadge";
import { StatusBadge } from "@/components/StatusBadge";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import type { Finding, User } from "@/lib/openapi.types";

function FindingsWorkbenchInner() {
  const searchParams = useSearchParams();
  const { hasRole } = useAuth();
  const [findings, setFindings] = useState<Finding[]>([]);
  const [users, setUsers] = useState<User[]>([]);
  const [statusFilter, setStatusFilter] = useState(searchParams.get("status") || "");
  const [severityFilter, setSeverityFilter] = useState(searchParams.get("severity") || "");
  const [frameworkFilter, setFrameworkFilter] = useState(searchParams.get("framework") || "");
  const [search, setSearch] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      setError(null);
      const params = new URLSearchParams();
      if (statusFilter) params.set("status", statusFilter);
      if (severityFilter) params.set("severity", severityFilter);
      if (frameworkFilter) params.set("framework", frameworkFilter);
      if (search.trim()) params.set("search", search.trim());
      const [rows, userList] = await Promise.all([api.listFindings(params), api.listUsers()]);
      setFindings(rows);
      setUsers(userList);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load findings");
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    load();
  }, [statusFilter, severityFilter, frameworkFilter, search]);

  const frameworks = Array.from(new Set(findings.map((f) => f.framework))).sort();
  const userById = new Map(users.map((u) => [u.id, u.full_name]));
  const hasFilters = Boolean(statusFilter || severityFilter || frameworkFilter || search.trim());

  const clearFilters = () => {
    setStatusFilter("");
    setSeverityFilter("");
    setFrameworkFilter("");
    setSearch("");
  };

  return (
    <AppShell>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-2xl font-extrabold tracking-tight text-navy-900">
              {t("findings.title")}
            </h1>
            <span
              aria-live="polite"
              aria-label={`${findings.length} findings`}
              className="tabular-nums rounded-full bg-navy-100 px-2.5 py-0.5 text-xs font-bold text-navy-800"
            >
              {findings.length}
            </span>
          </div>
          <p className="mt-1 text-sm text-slate-600">{t("findings.subtitle")}</p>
        </div>
      </div>

      <div className="mt-5 flex flex-wrap items-center gap-3 rounded-2xl border border-slate-200/80 bg-white p-4 shadow-card">
        <div className="relative min-w-[200px] flex-1">
          <Search
            className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-500"
            aria-hidden="true"
          />
          <input
            type="search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t("findings.searchPlaceholder")}
            aria-label="Search findings"
            className="w-full rounded-xl border border-slate-300 bg-slate-50/50 py-2 pl-9 pr-3 text-sm transition focus:border-navy-500 focus:bg-white"
          />
        </div>
        <select
          aria-label="Filter by status"
          value={statusFilter}
          onChange={(e) => setStatusFilter(e.target.value)}
          className="rounded-xl border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-navy-800"
        >
          <option value="">{t("findings.allStatuses")}</option>
          <option value="pass">{t("status.pass")}</option>
          <option value="fail">{t("status.fail")}</option>
          <option value="partial">{t("status.partial")}</option>
          <option value="unknown">{t("status.unknown")}</option>
        </select>
        <select
          aria-label="Filter by severity"
          value={severityFilter}
          onChange={(e) => setSeverityFilter(e.target.value)}
          className="rounded-xl border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-navy-800"
        >
          <option value="">{t("findings.allSeverities")}</option>
          <option value="critical">Critical</option>
          <option value="high">High</option>
          <option value="medium">Medium</option>
          <option value="low">Low</option>
        </select>
        <select
          aria-label="Filter by framework"
          value={frameworkFilter}
          onChange={(e) => setFrameworkFilter(e.target.value)}
          className="rounded-xl border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-navy-800"
        >
          <option value="">{t("findings.allFrameworks")}</option>
          {frameworks.map((fw) => (
            <option key={fw} value={fw}>
              {fw}
            </option>
          ))}
        </select>
        {hasFilters && (
          <button
            type="button"
            onClick={clearFilters}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-300 px-3 py-2 text-xs font-semibold text-slate-600 transition hover:bg-slate-50"
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            Reset
          </button>
        )}
      </div>

      {error && (
        <div
          role="alert"
          className="mt-4 rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800"
        >
          {error}
        </div>
      )}

      {loading ? (
        <div className="mt-5 space-y-3">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="h-16 animate-pulse rounded-2xl bg-white" />
          ))}
        </div>
      ) : findings.length === 0 ? (
        <div className="mt-5 flex flex-col items-center justify-center rounded-2xl border border-dashed border-slate-300 bg-white px-6 py-12 text-center shadow-card">
          <div className="flex h-11 w-11 items-center justify-center rounded-full bg-navy-50 text-navy-600">
            <ShieldAlert className="h-5 w-5" aria-hidden="true" />
          </div>
          <p className="mt-3 text-sm font-medium text-slate-600">{t("findings.empty")}</p>
        </div>
      ) : (
        <>
          {/* Mobile responsive card stack (prevents table overflow below md) */}
          <div className="mt-5 space-y-3 md:hidden">
            {findings.map((f) => (
              <button
                key={f.id}
                type="button"
                onClick={() => setSelectedId(f.id)}
                className="block w-full rounded-2xl border border-slate-200/80 bg-white p-4 text-left shadow-card transition active:scale-[0.99]"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="font-mono text-xs font-bold text-navy-700">
                      {f.control_id} · {f.framework}
                    </div>
                    <div className="mt-0.5 text-sm font-semibold text-navy-900">
                      {f.control_title}
                    </div>
                  </div>
                  <ChevronRight className="h-4 w-4 shrink-0 text-slate-600" aria-hidden="true" />
                </div>

                <div className="mt-2 truncate rounded-md bg-slate-50 px-2 py-1 font-mono text-[11px] text-slate-700">
                  {f.resource_id}
                </div>

                <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <StatusBadge status={f.status} />
                    <SeverityBadge severity={f.severity} />
                  </div>
                  <span className="text-[11px] text-slate-500">
                    {f.owner_user_id ? userById.get(f.owner_user_id) || "Assigned" : "Unassigned"}
                  </span>
                </div>
              </button>
            ))}
          </div>

          {/* Desktop interactive data table */}
          <div className="mt-5 hidden overflow-hidden rounded-2xl border border-slate-200/80 bg-white shadow-card md:block">
            <div className="overflow-x-auto">
              <table className="w-full text-left text-sm">
                <caption className="sr-only">Compliance findings</caption>
                <thead className="border-b border-slate-200 bg-slate-50/90 text-[11px] font-bold uppercase tracking-wider text-navy-700">
                  <tr>
                    <th scope="col" className="px-4 py-3.5">Control</th>
                    <th scope="col" className="px-4 py-3.5">Resource</th>
                    <th scope="col" className="px-4 py-3.5">Status</th>
                    <th scope="col" className="px-4 py-3.5">Severity</th>
                    <th scope="col" className="px-4 py-3.5">Owner</th>
                    <th scope="col" className="px-4 py-3.5">Last seen</th>
                    <th scope="col" className="w-8 px-2 py-3.5">
                      <span className="sr-only">Details</span>
                    </th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-100">
                  {findings.map((f) => (
                    <tr
                      key={f.id}
                      onClick={() => setSelectedId(f.id)}
                      className="group cursor-pointer transition hover:bg-navy-50/50"
                    >
                      <td className="px-4 py-3.5">
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            setSelectedId(f.id);
                          }}
                          aria-label={`View details for ${f.control_id} ${f.control_title} on ${f.resource_id}`}
                          className="block w-full rounded text-left"
                        >
                          <div className="font-mono text-xs font-bold text-navy-700">
                            {f.control_id} · {f.framework}
                          </div>
                          <div className="mt-0.5 text-sm font-semibold text-navy-900">
                            {f.control_title}
                          </div>
                        </button>
                      </td>
                      <td className="px-4 py-3.5">
                        <code className="rounded bg-slate-100 px-2 py-0.5 font-mono text-xs text-slate-700">
                          {f.resource_id}
                        </code>
                      </td>
                      <td className="px-4 py-3.5">
                        <StatusBadge status={f.status} />
                      </td>
                      <td className="px-4 py-3.5">
                        <SeverityBadge severity={f.severity} />
                      </td>
                      <td className="px-4 py-3.5 text-xs font-medium text-slate-700">
                        {f.owner_user_id ? (
                          <span className="inline-flex items-center gap-1.5 rounded-full bg-navy-50 px-2.5 py-0.5 text-navy-800">
                            {userById.get(f.owner_user_id) || "Assigned"}
                          </span>
                        ) : (
                          <span className="text-slate-600">Unassigned</span>
                        )}
                      </td>
                      <td className="tabular-nums px-4 py-3.5 text-xs text-slate-500">
                        {formatDateTime(currentLocale(), f.last_seen)}
                      </td>
                      <td className="px-2 py-3.5 text-slate-500 transition group-hover:text-navy-600">
                        <ChevronRight className="h-4 w-4" aria-hidden="true" />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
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
          <div className="h-24 animate-pulse rounded-2xl bg-white" />
        </AppShell>
      }
    >
      <FindingsWorkbenchInner />
    </Suspense>
  );
}
