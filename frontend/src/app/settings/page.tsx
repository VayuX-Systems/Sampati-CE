"use client";

import React, { useEffect, useState } from "react";
import { currentLocale, formatDateTime } from "@/i18n/locale";
import { Bot, CheckCircle2, KeyRound, Lock, Shield, Users } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import { useDialogFocus } from "@/lib/use-dialog-focus";
import { IntegrationSettings } from "@/components/IntegrationSettings";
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
  const [resetTarget, setResetTarget] = useState<User | null>(null);
  const [resetPasswordVal, setResetPasswordVal] = useState("");
  const resetDialogRef = useDialogFocus(Boolean(resetTarget), () => {
    setResetTarget(null);
    setResetPasswordVal("");
  });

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

  const handleResetUserPassword = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!resetTarget || resetPasswordVal.length < 10) return;
    setError(null);
    setMessage(null);
    try {
      await api.updateUser(resetTarget.id, { new_password: resetPasswordVal });
      setMessage(`Reset password for ${resetTarget.email}.`);
      setResetTarget(null);
      setResetPasswordVal("");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Password reset failed");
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
        <h1 className="text-2xl font-extrabold tracking-tight text-navy-900">
          {t("settings.title")}
        </h1>
        <p className="mt-1 text-sm text-slate-600">{t("settings.subtitle")}</p>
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

      <div className="mt-6 grid gap-6 lg:grid-cols-2">
        <section className="space-y-6">
          <div className="rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card">
            <div className="flex items-center gap-2">
              <Users className="h-4 w-4 text-navy-600" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-navy-900">
                {t("settings.usersHeading")}
              </h2>
            </div>
            <ul className="mt-3 divide-y divide-slate-100">
              {users.map((u) => (
                <li key={u.id} className="flex flex-wrap items-center justify-between gap-2 py-2.5 text-sm">
                  <div>
                    <div className="font-semibold text-navy-900">
                      {u.full_name}{" "}
                      {!u.is_active && (
                        <span className="ml-1 rounded bg-slate-200 px-1.5 py-0.5 text-[10px] font-bold uppercase text-slate-600">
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
                          className="rounded-lg border border-slate-300 bg-white px-2.5 py-1 text-xs font-bold uppercase text-navy-700"
                        >
                          <option value="viewer">viewer</option>
                          <option value="editor">editor</option>
                          <option value="admin">admin</option>
                        </select>
                        {me?.id !== u.id && (
                          <>
                            <button
                              type="button"
                              onClick={() => {
                                setResetTarget(u);
                                setResetPasswordVal("");
                              }}
                              aria-label={`Reset pwd for ${u.email}`}
                              className="rounded-lg border border-saffron-300 bg-saffron-50 px-2.5 py-1 text-[11px] font-semibold text-saffron-700 transition hover:bg-saffron-100"
                            >
                              Reset pwd
                            </button>
                            <button
                              type="button"
                              onClick={() => handleToggleUser(u)}
                              aria-label={`${u.is_active ? "Deactivate" : "Reactivate"} ${u.email}`}
                              className="rounded-lg border border-slate-300 px-2.5 py-1 text-[11px] font-semibold text-slate-700 transition hover:bg-slate-50"
                            >
                              {u.is_active ? "Deactivate" : "Reactivate"}
                            </button>
                          </>
                        )}
                      </>
                    ) : (
                      <span className="rounded bg-navy-50 px-2 py-0.5 text-xs font-bold uppercase text-navy-700">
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
                  <label htmlFor="settings-new-user-name" className="sr-only">
                    Full name
                  </label>
                  <input
                    id="settings-new-user-name"
                    required
                    placeholder="Full name"
                    value={fullName}
                    onChange={(e) => setFullName(e.target.value)}
                    className="rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-1.5 text-sm focus:bg-white"
                  />
                  <label htmlFor="settings-new-user-email" className="sr-only">
                    Email address
                  </label>
                  <input
                    id="settings-new-user-email"
                    required
                    type="email"
                    placeholder="Email"
                    value={email}
                    onChange={(e) => setEmail(e.target.value)}
                    className="rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-1.5 text-sm focus:bg-white"
                  />
                </div>
                <div className="grid gap-2 sm:grid-cols-2">
                  <label htmlFor="settings-new-user-password" className="sr-only">
                    Password (10 or more characters)
                  </label>
                  <input
                    id="settings-new-user-password"
                    required
                    type="password"
                    minLength={10}
                    placeholder="Password (10+ chars)"
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    className="rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-1.5 text-sm focus:bg-white"
                  />
                  <select
                    aria-label="User role"
                    value={role}
                    onChange={(e) => setRole(e.target.value as Role)}
                    className="rounded-xl border border-slate-300 bg-white px-3 py-1.5 text-sm font-medium text-navy-800"
                  >
                    <option value="viewer">Viewer</option>
                    <option value="editor">Editor</option>
                    <option value="admin">Admin</option>
                  </select>
                </div>
                <button
                  type="submit"
                  className="rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white shadow-2xs transition hover:bg-navy-700"
                >
                  Add local user
                </button>
              </form>
            )}
          </div>

          <form
            onSubmit={handlePasswordChange}
            className="space-y-3 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card"
          >
            <div className="flex items-center gap-2">
              <KeyRound className="h-4 w-4 text-navy-600" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-navy-900">Change password</h2>
            </div>
            <label htmlFor="settings-current-password" className="sr-only">
              Current password
            </label>
            <input
              id="settings-current-password"
              type="password"
              required
              placeholder="Current password"
              value={curPwd}
              onChange={(e) => setCurPwd(e.target.value)}
              className="w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-1.5 text-sm focus:bg-white"
            />
            <label htmlFor="settings-new-password" className="sr-only">
              New password (minimum 10 characters)
            </label>
            <input
              id="settings-new-password"
              type="password"
              required
              minLength={10}
              placeholder="New password (minimum 10 characters)"
              value={newPwd}
              onChange={(e) => setNewPwd(e.target.value)}
              className="w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-1.5 text-sm focus:bg-white"
            />
            <button
              type="submit"
              className="rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white shadow-2xs transition hover:bg-navy-700"
            >
              Update password
            </button>
          </form>
        </section>

        <section className="space-y-6">
          <div className="rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card">
            <div className="flex items-center gap-2">
              <Bot className="h-4 w-4 text-navy-600" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-navy-900">
                {t("settings.aiHeading")}
              </h2>
            </div>
            {ai && (
              <div className="mt-2 flex flex-wrap items-center gap-2 text-xs text-slate-600">
                <span className="inline-flex items-center gap-1 rounded-md bg-navy-50 px-2 py-0.5 font-mono font-bold text-navy-700">
                  {ai.provider}
                </span>
                <span>Source: {ai.source}</span>
                <span className="inline-flex items-center gap-1 text-emerald-700">
                  <Lock className="h-3 w-3" aria-hidden="true" />
                  Key stored: {ai.has_api_key ? "yes (encrypted)" : "no"}
                </span>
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
                    className="rounded-xl border border-slate-300 bg-white px-3 py-1.5 text-sm font-medium text-navy-800"
                  >
                    <option value="none">None (offline template)</option>
                    <option value="openai">OpenAI-compatible</option>
                    <option value="anthropic">Anthropic</option>
                    <option value="ollama">Ollama (local)</option>
                  </select>
                  <label htmlFor="settings-ai-model" className="sr-only">
                    AI model
                  </label>
                  <input
                    id="settings-ai-model"
                    placeholder="Model (e.g. gpt-4o-mini)"
                    value={aiModel}
                    onChange={(e) => setAiModel(e.target.value)}
                    className="rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-1.5 text-sm focus:bg-white"
                  />
                </div>
                <label htmlFor="settings-ai-base-url" className="sr-only">
                  AI base URL (optional)
                </label>
                <input
                  id="settings-ai-base-url"
                  placeholder="Base URL (optional, e.g. http://localhost:11434)"
                  value={aiBaseUrl}
                  onChange={(e) => setAiBaseUrl(e.target.value)}
                  className="w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-1.5 text-sm focus:bg-white"
                />
                {aiProvider !== "none" && aiProvider !== "ollama" && (
                  <>
                    <label htmlFor="settings-ai-api-key" className="sr-only">
                      AI API key
                    </label>
                    <input
                      id="settings-ai-api-key"
                      type="password"
                      placeholder="API Key (stored encrypted; leave blank to keep existing)"
                      value={aiApiKey}
                      onChange={(e) => setAiApiKey(e.target.value)}
                      className="w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-1.5 text-sm focus:bg-white"
                    />
                  </>
                )}
                <button
                  type="submit"
                  className="rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white shadow-2xs transition hover:bg-navy-700"
                >
                  Save AI configuration
                </button>
              </form>
            )}
          </div>

          <div className="rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card">
            <div className="flex items-center gap-2">
              <Shield className="h-4 w-4 text-saffron-600" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-navy-900">
                {t("settings.piiTesterHeading")}
              </h2>
            </div>
            <label htmlFor="settings-pii-sample" className="sr-only">
              Sample text for Indian PII redaction preview
            </label>
            <textarea
              id="settings-pii-sample"
              rows={2}
              value={sampleText}
              placeholder="Paste text containing Aadhaar, PAN, GSTIN, email, or Indian phone to verify redaction..."
              onChange={(e) => setSampleText(e.target.value)}
              className="mt-2.5 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-2 text-xs focus:bg-white"
            />
            <button
              type="button"
              disabled={!sampleText.trim()}
              onClick={handleRedactTest}
              className="mt-2 rounded-xl bg-navy-600 px-3.5 py-2 text-xs font-semibold text-white shadow-2xs transition hover:bg-navy-700 disabled:opacity-60"
            >
              Preview redaction
            </button>
            {redactedOut && (
              <div className="mt-3 rounded-xl border border-slate-200 bg-navy-950 p-3 text-xs text-slate-100">
                <div className="font-mono leading-relaxed">{redactedOut.redacted_text}</div>
                <div className="mt-2 font-mono text-[11px] text-saffron-300">
                  Detected: {JSON.stringify(redactedOut.counts)}
                </div>
              </div>
            )}
          </div>
        </section>
      </div>

      <section className="mt-6 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-base font-bold tracking-tight text-navy-900">
              {t("settings.auditHeading")}
            </h2>
            <p className="mt-0.5 text-xs text-slate-500">
              Immutable SQLite trigger-enforced ledger
            </p>
          </div>
          <div className="flex gap-2">
            <label htmlFor="settings-audit-filter" className="sr-only">
              Filter audit events by action
            </label>
            <input
              id="settings-audit-filter"
              placeholder="Filter action (e.g. export.create)"
              value={auditFilter}
              onChange={(e) => setAuditFilter(e.target.value)}
              className="w-60 sm:w-72 rounded-xl border border-slate-300 bg-slate-50/50 px-3 py-1.5 text-xs focus:bg-white"
            />
            <button
              type="button"
              onClick={() => load(auditFilter)}
              className="rounded-xl border border-navy-200 bg-white px-3 py-1.5 text-xs font-semibold text-navy-700 transition hover:bg-navy-50"
            >
              Filter
            </button>
          </div>
        </div>
        <div className="mt-3 overflow-x-auto">
          <table className="w-full text-left text-xs">
            <caption className="sr-only">Append-only audit log</caption>
            <thead className="border-b border-slate-200 text-[11px] font-bold uppercase tracking-wider text-slate-500">
              <tr>
                <th scope="col" className="py-2.5 pr-4">Timestamp</th>
                <th scope="col" className="py-2.5 pr-4">Action</th>
                <th scope="col" className="py-2.5 pr-4">Actor</th>
                <th scope="col" className="py-2.5">Target</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100">
              {events.map((ev) => (
                <tr key={ev.id} className="hover:bg-slate-50/60">
                  <td className="tabular-nums py-2.5 pr-4 text-slate-500">
                    {formatDateTime(currentLocale(), ev.at)}
                  </td>
                  <td className="py-2.5 pr-4">
                    <code className="rounded bg-navy-50 px-1.5 py-0.5 font-mono font-semibold text-navy-700">
                      {ev.action}
                    </code>
                  </td>
                  <td className="py-2.5 pr-4 font-medium text-navy-900">{ev.actor}</td>
                  <td className="py-2.5 font-mono text-slate-500">{ev.target}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      {hasRole("admin") && <IntegrationSettings />}
      {resetTarget && (
        <div
          ref={resetDialogRef}
          tabIndex={-1}
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-950/50 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-labelledby="reset-password-dialog-title"
        >
          <form
            onSubmit={handleResetUserPassword}
            className="w-full max-w-md space-y-4 rounded-2xl bg-white p-6 shadow-2xl"
          >
            <h2
              id="reset-password-dialog-title"
              className="text-lg font-extrabold tracking-tight text-navy-900"
            >
              Reset user password
            </h2>
            <p className="text-xs text-slate-600">
              Set a new temporary password for <strong>{resetTarget.email}</strong> (minimum 10 characters).
            </p>
            <label htmlFor="settings-reset-password" className="sr-only">
              New password for {resetTarget.email}
            </label>
            <input
              id="settings-reset-password"
              type="password"
              required
              minLength={10}
              placeholder="New password (minimum 10 characters)"
              value={resetPasswordVal}
              onChange={(e) => setResetPasswordVal(e.target.value)}
              className="w-full rounded-xl border border-slate-300 px-3.5 py-2 text-sm"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  setResetTarget(null);
                  setResetPasswordVal("");
                }}
                className="rounded-xl border border-slate-300 px-4 py-2 text-xs font-semibold text-slate-700"
              >
                Cancel
              </button>
              <button
                type="submit"
                className="rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white hover:bg-navy-700"
              >
                Set password
              </button>
            </div>
          </form>
        </div>
      )}
    </AppShell>
  );
}
