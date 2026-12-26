"use client";

import React, { useEffect, useState } from "react";
import { AppShell } from "@/components/AppShell";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import type { AIStatus, AuditEvent, Role, User } from "@/lib/openapi.types";

export default function SettingsPage() {
  const { user: me, hasRole, setSession } = useAuth();
  const [users, setUsers] = useState<User[]>([]);
  const [events, setEvents] = useState<AuditEvent[]>([]);
  const [auditFilter, setAuditFilter] = useState("");
  const [ai, setAi] = useState<AIStatus | null>(null);

  const [email, setEmail] = useState("");
  const [fullName, setFullName] = useState("");
  const [password, setPassword] = useState("");
  const [role, setRole] = useState<Role>("viewer");

  const [curPwd, setCurPwd] = useState("");
  const [newPwd, setNewPwd] = useState("");

  const [aiProvider, setAiProvider] = useState<"none" | "openai" | "anthropic" | "ollama">("none");
  const [aiModel, setAiModel] = useState("");
  const [aiBaseUrl, setAiBaseUrl] = useState("");
  const [aiApiKey, setAiApiKey] = useState("");

  const [sampleText, setSampleText] = useState("");
  const [redactedOut, setRedactedOut] = useState<{ redacted_text: string; counts: Record<string, number> } | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = async (filterVal = auditFilter) => {
    try {
      const [u, a, s] = await Promise.all([
        api.listUsers(),
        api.listAuditEvents(filterVal.trim() || undefined),
        api.aiStatus(),
      ]);
      setUsers(u);
      setEvents(a);
      setAi(s);
      setAiProvider((s.provider as "none" | "openai" | "anthropic" | "ollama") || "none");
      setAiModel(s.model || "");
      setAiBaseUrl(s.base_url || "");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load settings");
    }
  };

  useEffect(() => {
    load();
  }, []);

  const handleAddUser = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setMessage(null);
    try {
      await api.createUser({ email, full_name: fullName, password, role });
      setEmail("");
      setFullName("");
      setPassword("");
      setMessage("Local user created.");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to create user");
    }
  };

  const handleToggleUser = async (target: User) => {
    setError(null);
    setMessage(null);
    try {
      await api.updateUser(target.id, { is_active: !target.is_active });
      setMessage(`Updated ${target.email}.`);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to update user");
    }
  };

  const handleChangeRole = async (target: User, nextRole: Role) => {
    setError(null);
    setMessage(null);
    try {
      await api.updateUser(target.id, { role: nextRole });
      setMessage(`Updated role for ${target.email} to ${nextRole}.`);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to update role");
    }
  };

  const handlePasswordChange = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setMessage(null);
    try {
      const resp = await api.changePassword(curPwd, newPwd);
      setSession(resp.access_token, resp.user);
      setCurPwd("");
      setNewPwd("");
      setMessage("Password updated and prior session token revoked.");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Password change failed");
    }
  };

  const handleSaveAi = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setMessage(null);
    try {
      const updated = await api.updateAiConfig({
        provider: aiProvider,
        model: aiModel,
        base_url: aiBaseUrl,
        api_key: aiApiKey || undefined,
        enabled: aiProvider !== "none",
      });
      setAi(updated);
      setAiApiKey("");
      setMessage("AI provider config saved (API key encrypted at rest).");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to save AI config");
    }
  };

  const handleRedactTest = async () => {
    try {
      setRedactedOut(await api.redactPreview(sampleText));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Redaction preview failed");
    }
  };

  return (
    <AppShell>
      <div>
        <h1 className="text-2xl font-bold text-navy-900">{t("settings.title")}</h1>
        <p className="mt-1 text-sm text-slate-600">{t("settings.subtitle")}</p>
      </div>

      {message && (
        <div role="status" className="mt-4 rounded-lg border border-emerald-200 bg-emerald-50 p-3 text-sm text-emerald-800">
          {message}
        </div>
      )}
      {error && (
        <div role="alert" className="mt-4 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
          {error}
        </div>
      )}

      <div className="mt-6 grid gap-6 lg:grid-cols-2">
        <section className="space-y-6">
          <div className="rounded-xl border border-slate-200 bg-white p-5 shadow-sm">
            <h2 className="text-base font-bold text-navy-900">{t("settings.usersHeading")}</h2>
            <ul className="mt-3 divide-y divide-slate-100">
              {users.map((u) => (
                <li key={u.id} className="flex flex-wrap items-center justify-between gap-2 py-2.5 text-sm">
                  <div>
                    <div className="font-semibold text-navy-900">
                      {u.full_name}{" "}
                      {!u.is_active && (
                        <span className="ml-1 rounded bg-slate-200 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-slate-600">
                          Inactive
                        </span>
                      )}
                    </div>
                    <div className="text-xs text-slate-500">{u.email}</div>
                  </div>
                  <div className="flex items-center gap-2">
                    {hasRole("admin") ? (
                      <>
                        <select
                          aria-label={`Role for ${u.email}`}
                          value={u.role}
                          onChange={(e) => handleChangeRole(u, e.target.value as Role)}
                          className="rounded border border-slate-300 bg-white px-2 py-1 text-xs font-semibold uppercase text-navy-700"
                        >
                          <option value="viewer">viewer</option>
                          <option value="editor">editor</option>
                          <option value="admin">admin</option>
                        </select>
                        {me?.id !== u.id && (
                          <button
                            type="button"
                            onClick={() => handleToggleUser(u)}
                            className="rounded border border-slate-300 px-2 py-1 text-[11px] font-medium text-slate-700 hover:bg-slate-50"
                          >
                            {u.is_active ? "Deactivate" : "Reactivate"}
                          </button>
                        )}
                      </>
                    ) : (
                      <span className="rounded bg-navy-50 px-2 py-0.5 text-xs font-semibold uppercase text-navy-700">
                        {u.role}
                      </span>
                    )}
                  </div>
                </li>
              ))}
            </ul>

            {hasRole("admin") && (
              <form onSubmit={handleAddUser} className="mt-4 space-y-2.5 border-t border-slate-100 pt-4">
                <div className="grid gap-2 sm:grid-cols-2">
                  <input
                    required
                    placeholder="Full name"
                    value={fullName}
                    onChange={(e) => setFullName(e.target.value)}
                    className="rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
                  />
                  <input
                    required
                    type="email"
                    placeholder="Email"
                    value={email}
                    onChange={(e) => setEmail(e.target.value)}
                    className="rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
                  />
                </div>
                <div className="grid gap-2 sm:grid-cols-2">
                  <input
                    required
                    type="password"
                    minLength={10}
                    placeholder="Password (10+ chars)"
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    className="rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
                  />
                  <select
                    aria-label="User role"
                    value={role}
                    onChange={(e) => setRole(e.target.value as Role)}
                    className="rounded-lg border border-slate-300 bg-white px-3 py-1.5 text-sm"
                  >
                    <option value="viewer">Viewer</option>
                    <option value="editor">Editor</option>
                    <option value="admin">Admin</option>
                  </select>
                </div>
                <button
                  type="submit"
                  className="rounded-lg bg-navy-600 px-4 py-1.5 text-xs font-semibold text-white hover:bg-navy-700"
                >
                  Add local user
                </button>
              </form>
            )}
          </div>

          <form onSubmit={handlePasswordChange} className="space-y-3 rounded-xl border border-slate-200 bg-white p-5 shadow-sm">
            <h2 className="text-base font-bold text-navy-900">Change password</h2>
            <input
              type="password"
              required
              placeholder="Current password"
              value={curPwd}
              onChange={(e) => setCurPwd(e.target.value)}
              className="w-full rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
            />
            <input
              type="password"
              required
              minLength={10}
              placeholder="New password (10+ chars)"
              value={newPwd}
              onChange={(e) => setNewPwd(e.target.value)}
              className="w-full rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
            />
            <button
              type="submit"
              className="rounded-lg bg-navy-600 px-4 py-1.5 text-xs font-semibold text-white hover:bg-navy-700"
            >
              Update password
            </button>
          </form>
        </section>

        <section className="space-y-6">
          <div className="rounded-xl border border-slate-200 bg-white p-5 shadow-sm">
            <h2 className="text-base font-bold text-navy-900">{t("settings.aiHeading")}</h2>
            {ai && (
              <div className="mt-1 text-xs text-slate-600">
                Active: <code className="font-mono font-semibold text-navy-700">{ai.provider}</code> ·{" "}
                Source: {ai.source} · Key stored: {ai.has_api_key ? "yes (encrypted)" : "no"}
              </div>
            )}
            {hasRole("admin") && (
              <form onSubmit={handleSaveAi} className="mt-3 space-y-2.5">
                <div className="grid gap-2 sm:grid-cols-2">
                  <select
                    aria-label="AI Provider"
                    value={aiProvider}
                    onChange={(e) =>
                      setAiProvider(e.target.value as "none" | "openai" | "anthropic" | "ollama")
                    }
                    className="rounded-lg border border-slate-300 bg-white px-3 py-1.5 text-sm"
                  >
                    <option value="none">None (offline template)</option>
                    <option value="openai">OpenAI-compatible</option>
                    <option value="anthropic">Anthropic</option>
                    <option value="ollama">Ollama (local)</option>
                  </select>
                  <input
                    placeholder="Model (e.g. gpt-4o-mini / llama3.2)"
                    value={aiModel}
                    onChange={(e) => setAiModel(e.target.value)}
                    className="rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
                  />
                </div>
                <input
                  placeholder="Base URL (optional, e.g. http://localhost:11434)"
                  value={aiBaseUrl}
                  onChange={(e) => setAiBaseUrl(e.target.value)}
                  className="w-full rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
                />
                {aiProvider !== "none" && aiProvider !== "ollama" && (
                  <input
                    type="password"
                    placeholder="API Key (stored encrypted; leave blank to keep existing)"
                    value={aiApiKey}
                    onChange={(e) => setAiApiKey(e.target.value)}
                    className="w-full rounded-lg border border-slate-300 px-3 py-1.5 text-sm"
                  />
                )}
                <button
                  type="submit"
                  className="rounded-lg bg-navy-600 px-4 py-1.5 text-xs font-semibold text-white hover:bg-navy-700"
                >
                  Save AI configuration
                </button>
              </form>
            )}
          </div>

          <div className="rounded-xl border border-slate-200 bg-white p-5 shadow-sm">
            <h2 className="text-base font-bold text-navy-900">{t("settings.piiTesterHeading")}</h2>
            <textarea
              rows={2}
              value={sampleText}
              placeholder="Paste text containing Aadhaar, PAN, GSTIN, email, or Indian phone to verify redaction..."
              onChange={(e) => setSampleText(e.target.value)}
              className="mt-2 w-full rounded-lg border border-slate-300 px-3 py-2 text-xs"
            />
            <button
              type="button"
              disabled={!sampleText.trim()}
              onClick={handleRedactTest}
              className="mt-2 rounded-lg bg-navy-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-navy-700 disabled:opacity-60"
            >
              Preview redaction
            </button>
            {redactedOut && (
              <div className="mt-2 rounded bg-slate-50 p-2.5 text-xs">
                <div className="font-mono text-navy-900">{redactedOut.redacted_text}</div>
                <div className="mt-1 text-slate-500">
                  Detected: {JSON.stringify(redactedOut.counts)}
                </div>
              </div>
            )}
          </div>
        </section>
      </div>

      <section className="mt-6 rounded-xl border border-slate-200 bg-white p-5 shadow-sm">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-base font-bold text-navy-900">{t("settings.auditHeading")}</h2>
          <div className="flex gap-2">
            <input
              placeholder="Filter by action (e.g. export.created)"
              value={auditFilter}
              onChange={(e) => setAuditFilter(e.target.value)}
              className="rounded-lg border border-slate-300 px-3 py-1 text-xs"
            />
            <button
              type="button"
              onClick={() => load(auditFilter)}
              className="rounded-lg border border-navy-200 px-3 py-1 text-xs font-semibold text-navy-700 hover:bg-navy-50"
            >
              Filter
            </button>
          </div>
        </div>
        <div className="mt-3 overflow-x-auto">
          <table className="w-full text-left text-xs">
            <thead className="border-b border-slate-200 text-slate-500">
              <tr>
                <th className="py-2 pr-4">Timestamp</th>
                <th className="py-2 pr-4">Action</th>
                <th className="py-2 pr-4">Actor</th>
                <th className="py-2">Target</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100">
              {events.map((ev) => (
                <tr key={ev.id}>
                  <td className="py-2 pr-4 text-slate-500">{new Date(ev.at).toLocaleString()}</td>
                  <td className="py-2 pr-4 font-mono font-semibold text-navy-700">{ev.action}</td>
                  <td className="py-2 pr-4 text-slate-700">{ev.actor}</td>
                  <td className="py-2 font-mono text-slate-500">{ev.target}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </AppShell>
  );
}
