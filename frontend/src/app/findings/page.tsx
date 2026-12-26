"use client";

import React, { useEffect, useState } from "react";
import { Search } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { FindingDrawer } from "@/components/FindingDrawer";
import { SeverityBadge } from "@/components/SeverityBadge";
import { StatusBadge } from "@/components/StatusBadge";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import type { Finding, User } from "@/lib/openapi.types";

export default function FindingsPage() {
  const { hasRole } = useAuth();
  const [findings, setFindings] = useState<Finding[]>([]);
  const [users, setUsers] = useState<User[]>([]);
  const [statusFilter, setStatusFilter] = useState("");
  const [severityFilter, setSeverityFilter] = useState("");
  const [frameworkFilter, setFrameworkFilter] = useState("");
  const [search, setSearch] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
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
    }
  };

  useEffect(() => {
    load();
  }, [statusFilter, severityFilter, frameworkFilter, search]);

  const frameworks = Array.from(new Set(findings.map((f) => f.framework))).sort();
  const userById = new Map(users.map((u) => [u.id, u.full_name]));

  return (
    <AppShell>
      <div>
        <h1 className="text-2xl font-bold text-navy-900">{t("findings.title")}</h1>
        <p className="mt-1 text-sm text-slate-600">{t("findings.subtitle")}</p>
      </div>

      <div className="mt-5 flex flex-wrap gap-3 rounded-xl border border-slate-200 bg-white p-4 shadow-sm">
        <div className="relative min-w-[220px] flex-1">
          <Search className="pointer-events-none absolute left-3 top-2.5 h-4 w-4 text-slate-400" aria-hidden="true" />
          <input
            type="search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t("findings.searchPlaceholder")}
            aria-label="Search findings"
            className="w-full rounded-lg border border-slate-300 py-2 pl-9 pr-3 text-sm"
          />
        </div>
        <select
          aria-label="Filter by status"
          value={statusFilter}
          onChange={(e) => setStatusFilter(e.target.value)}
          className="rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm"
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
          className="rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm"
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
          className="rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm"
        >
          <option value="">{t("findings.allFrameworks")}</option>
          {frameworks.map((fw) => (
            <option key={fw} value={fw}>
              {fw}
            </option>
          ))}
        </select>
      </div>

      {error && (
        <div role="alert" className="mt-4 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
          {error}
        </div>
      )}

      <div className="mt-5 overflow-hidden rounded-xl border border-slate-200 bg-white shadow-sm">
        <div className="overflow-x-auto">
          <table className="w-full text-left text-sm">
            <thead className="border-b border-slate-200 bg-navy-50/70 text-xs font-semibold uppercase tracking-wide text-navy-700">
              <tr>
                <th className="px-4 py-3">Control</th>
                <th className="px-4 py-3">Resource</th>
                <th className="px-4 py-3">Status</th>
                <th className="px-4 py-3">Severity</th>
                <th className="px-4 py-3">Owner</th>
                <th className="px-4 py-3">Last seen</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100">
              {findings.length === 0 ? (
                <tr>
                  <td colSpan={6} className="px-4 py-10 text-center text-sm text-slate-500">
                    {t("findings.empty")}
                  </td>
                </tr>
              ) : (
                findings.map((f) => (
                  <tr
                    key={f.id}
                    onClick={() => setSelectedId(f.id)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        setSelectedId(f.id);
                      }
                    }}
                    tabIndex={0}
                    className="cursor-pointer transition hover:bg-navy-50/40"
                  >
                    <td className="px-4 py-3">
                      <div className="font-mono text-xs font-semibold text-navy-700">
                        {f.control_id} · {f.framework}
                      </div>
                      <div className="text-sm font-medium text-navy-900">{f.control_title}</div>
                    </td>
                    <td className="px-4 py-3 font-mono text-xs text-slate-700">{f.resource_id}</td>
                    <td className="px-4 py-3">
                      <StatusBadge status={f.status} />
                    </td>
                    <td className="px-4 py-3">
                      <SeverityBadge severity={f.severity} />
                    </td>
                    <td className="px-4 py-3 text-xs text-slate-600">
                      {f.owner_user_id ? userById.get(f.owner_user_id) || "Assigned" : "Unassigned"}
                    </td>
                    <td className="px-4 py-3 text-xs text-slate-500">
                      {new Date(f.last_seen).toLocaleString()}
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>
      </div>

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
