"use client";

import React, { useEffect, useState } from "react";
import { currentLocale, formatDateTime } from "@/i18n/locale";
import { Bot, Building2, CheckCircle2, KeyRound, Lock, Shield, Users } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import { useDialogFocus } from "@/lib/use-dialog-focus";
import { EnterpriseUpgradeCard } from "@/components/EnterpriseUpgrade";
import { IntegrationSettings } from "@/components/IntegrationSettings";
import type {
  AIStatus,
  AuditEvent,
  OrganizationProfile,
  SessionInfo,
  User,
} from "@/lib/openapi.types";

export default function SettingsPage() {
  const { hasRole, setSession } = useAuth();
  const [events, setEvents] = useState<AuditEvent[]>([]);
  const [auditFilter, setAuditFilter] = useState("");
  const [ai, setAi] = useState<AIStatus | null>(null);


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

  const [orgProfile, setOrgProfile] = useState<OrganizationProfile | null>(null);
  const [sessions, setSessions] = useState<SessionInfo[]>([]);
  const [sampleText, setSampleText] = useState("");
  const [redactedOut, setRedactedOut] = useState<{ redacted_text: string; counts: Record<string, number> } | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = async (filterVal = auditFilter) => {
    try {
      const [a, s, profile, liveSessions] = await Promise.all([
        api.listAuditEvents(filterVal.trim() || undefined),
        api.aiStatus(),
        api.organizationProfile().catch(() => null),
        api.listSessions().catch(() => [] as SessionInfo[]),
      ]);
      setSessions(liveSessions);
      if (profile) setOrgProfile(profile);
      setEvents(a);
      setAi(s);
      setAiProvider((s.provider as "none" | "openai" | "anthropic" | "ollama") || "none");
      setAiModel(s.model || "");
      setAiBaseUrl(s.base_url || "");
    } catch (err) {
      setError(err instanceof Error ? err.message : t("settings.loadFailed"));
    }
  };

  useEffect(() => {
    load();
  }, []);

  const handleResetUserPassword = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!resetTarget || resetPasswordVal.length < 10) return;
    setError(null);
    setMessage(null);
    try {
      await api.updateUser(resetTarget.id, { new_password: resetPasswordVal });
      setMessage(t("settings.passwordResetNotice").replace("{email}", () => resetTarget.email));
      setResetTarget(null);
      setResetPasswordVal("");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("settings.passwordResetFailed"));
    }
  };

  const handlePasswordChange = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setMessage(null);
    try {
      const resp = await api.changePassword(curPwd, newPwd);
      setSession(resp.user, resp.session_expires_at);
      setCurPwd("");
      setNewPwd("");
      setMessage(t("settings.passwordUpdated"));
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("settings.passwordChangeFailed"));
    }
  };

  const handleRevokeSession = async (session: SessionInfo) => {
    setError(null);
    setMessage(null);
    try {
      await api.revokeSession(session.id);
      if (session.current) {
        window.location.assign("/login");
        return;
      }
      setMessage(t("settings.sessionRevoked"));
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("settings.sessionRevokeFailed"));
    }
  };

  const handleSignOutEverywhere = async () => {
    setError(null);
    setMessage(null);
    try {
      await api.revokeAllSessions();
      window.location.assign("/login");
    } catch (err) {
      setError(err instanceof Error ? err.message : t("settings.sessionRevokeFailed"));
    }
  };

  const handleSaveOrganization = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!orgProfile) return;
    setError(null);
    setMessage(null);
    try {
      const updated = await api.updateOrganizationProfile({
        org_name: orgProfile.org_name.trim(),
        entity_name: orgProfile.entity_name.trim(),
        industry: orgProfile.industry.trim(),
        country: orgProfile.country.trim().toUpperCase(),
      });
      setOrgProfile(updated);
      setMessage(t("settings.organizationSaved"));
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("settings.organizationSaveFailed"));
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
      setMessage(t("settings.aiConfigSaved"));
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("settings.aiConfigSaveFailed"));
    }
  };

  const handleRedactTest = async () => {
    try {
      setRedactedOut(await api.redactPreview(sampleText));
    } catch (err) {
      setError(err instanceof Error ? err.message : t("settings.redactionPreviewFailed"));
    }
  };

  return (
    <AppShell>
      <div>
        <h1 className="text-2xl font-extrabold tracking-tight text-primary">
          {t("settings.title")}
        </h1>
        <p className="mt-1 text-sm text-muted">{t("settings.subtitle")}</p>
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

      <div className="mt-6 grid gap-6 lg:grid-cols-2">
        <section className="space-y-6">
          {orgProfile && hasRole("admin") && (
            <form
              onSubmit={handleSaveOrganization}
              className="space-y-3 rounded-2xl border border-line bg-card p-5 shadow-card"
            >
              <div className="flex items-center gap-2">
                <Building2 className="h-4 w-4 text-primary" aria-hidden="true" />
                <h2 className="text-base font-bold tracking-tight text-primary">
                  {t("settings.organizationHeading")}
                </h2>
              </div>
              <p className="text-sm text-muted">{t("settings.organizationNote")}</p>
              <div>
                <label htmlFor="settings-org-name" className="block text-xs font-semibold text-primary">
                  {t("settings.orgName")}
                </label>
                <input
                  id="settings-org-name"
                  required
                  maxLength={200}
                  value={orgProfile.org_name}
                  onChange={(e) => setOrgProfile({ ...orgProfile, org_name: e.target.value })}
                  className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-sm focus:bg-card"
                />
              </div>
              <div>
                <label htmlFor="settings-entity-name" className="block text-xs font-semibold text-primary">
                  {t("settings.entityName")}
                </label>
                <input
                  id="settings-entity-name"
                  required
                  maxLength={200}
                  value={orgProfile.entity_name}
                  onChange={(e) => setOrgProfile({ ...orgProfile, entity_name: e.target.value })}
                  className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-sm focus:bg-card"
                />
              </div>
              <div className="grid gap-3 sm:grid-cols-2">
                <div>
                  <label htmlFor="settings-industry" className="block text-xs font-semibold text-primary">
                    {t("settings.industry")}
                  </label>
                  <input
                    id="settings-industry"
                    required
                    maxLength={100}
                    value={orgProfile.industry}
                    onChange={(e) => setOrgProfile({ ...orgProfile, industry: e.target.value })}
                    className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-sm focus:bg-card"
                  />
                </div>
                <div>
                  <label htmlFor="settings-country" className="block text-xs font-semibold text-primary">
                    {t("settings.country")}
                  </label>
                  <input
                    id="settings-country"
                    required
                    minLength={2}
                    maxLength={2}
                    pattern="[A-Za-z]{2}"
                    placeholder={t("settings.countryPlaceholder")}
                    value={orgProfile.country}
                    onChange={(e) =>
                      setOrgProfile({ ...orgProfile, country: e.target.value.toUpperCase() })
                    }
                    className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-sm uppercase focus:bg-card"
                  />
                </div>
              </div>
              <button
                type="submit"
                className="rounded-xl bg-action px-4 py-2 text-xs font-semibold text-action-text shadow-2xs transition hover:bg-action-hover"
              >
                {t("settings.saveOrganization")}
              </button>
            </form>
          )}

          <div className="rounded-2xl border border-line bg-card p-5 shadow-card">
            <div className="flex items-center gap-2">
              <Users className="h-4 w-4 text-primary" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-primary">{t("settings.usersHeading")}</h2>
            </div>
            <p className="mt-2 text-sm text-muted">{t("settings.singleAdminNote")}</p>
            <EnterpriseUpgradeCard />
          </div>

          <form
            onSubmit={handlePasswordChange}
            className="space-y-3 rounded-2xl border border-line bg-card p-5 shadow-card"
          >
            <div className="flex items-center gap-2">
              <KeyRound className="h-4 w-4 text-primary" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-primary">{t("settings.changePassword")}</h2>
            </div>
            <label htmlFor="settings-current-password" className="sr-only">
              {t("settings.currentPassword")}
            </label>
            <input
              id="settings-current-password"
              type="password"
              required
              placeholder={t("settings.currentPassword")}
              value={curPwd}
              onChange={(e) => setCurPwd(e.target.value)}
              className="w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-sm focus:bg-card"
            />
            <label htmlFor="settings-new-password" className="sr-only">
              {t("settings.newPassword")}
            </label>
            <input
              id="settings-new-password"
              type="password"
              required
              minLength={10}
              placeholder={t("settings.newPassword")}
              value={newPwd}
              onChange={(e) => setNewPwd(e.target.value)}
              className="w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-sm focus:bg-card"
            />
            <button
              type="submit"
              className="rounded-xl bg-action px-4 py-2 text-xs font-semibold text-action-text shadow-2xs transition hover:bg-action-hover"
            >
              {t("settings.updatePassword")}
            </button>
          </form>

          <div className="space-y-3 rounded-2xl border border-line bg-card p-5 shadow-card">
            <div className="flex items-center gap-2">
              <Shield className="h-4 w-4 text-primary" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-primary">
                {t("settings.sessionsHeading")}
              </h2>
            </div>
            <p className="text-sm text-muted">{t("settings.sessionsNote")}</p>
            {sessions.length === 0 ? (
              <p className="text-sm text-muted">{t("settings.sessionsEmpty")}</p>
            ) : (
              <ul className="space-y-2">
                {sessions.map((session) => (
                  <li
                    key={session.id}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-line bg-surface-muted px-3 py-2"
                  >
                    <div className="min-w-0 text-sm">
                      <p className="font-semibold text-primary">
                        {session.current
                          ? t("settings.sessionCurrent")
                          : session.client_ip || t("settings.sessionUnknownDevice")}
                      </p>
                      <p className="truncate text-xs text-muted">
                        {session.user_agent || t("settings.sessionUnknownDevice")}
                      </p>
                      <p className="text-xs text-muted">
                        {t("settings.sessionLastSeen").replace(
                          "{date}",
                          () => formatDateTime(currentLocale(), session.last_seen_at)
                        )}
                        {" · "}
                        {t("settings.sessionExpires").replace(
                          "{date}",
                          () => formatDateTime(currentLocale(), session.expires_at)
                        )}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => handleRevokeSession(session)}
                      className="rounded-xl border border-line-strong px-3 py-1.5 text-xs font-semibold text-primary transition hover:bg-card"
                    >
                      {t("settings.sessionRevoke")}
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <div className="border-t border-line pt-3">
              <button
                type="button"
                onClick={handleSignOutEverywhere}
                className="rounded-xl bg-action px-4 py-2 text-xs font-semibold text-action-text shadow-2xs transition hover:bg-action-hover"
              >
                {t("settings.signOutEverywhere")}
              </button>
              <p className="mt-2 text-xs text-muted">{t("settings.signOutEverywhereNote")}</p>
            </div>
          </div>
        </section>

        <section className="space-y-6">
          <div className="rounded-2xl border border-line bg-card p-5 shadow-card">
            <div className="flex items-center gap-2">
              <Bot className="h-4 w-4 text-primary" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-primary">
                {t("settings.aiHeading")}
              </h2>
            </div>
            {ai && (
              <div className="mt-2 flex flex-wrap items-center gap-2 text-xs text-muted">
                <span className="inline-flex items-center gap-1 rounded-md bg-surface-muted px-2 py-0.5 font-mono font-bold text-primary">
                  {ai.provider}
                </span>
                <span>{t("settings.sourceLabel")} {ai.source}</span>
                <span className="inline-flex items-center gap-1 text-success-strong">
                  <Lock className="h-3 w-3" aria-hidden="true" />
                  {t("settings.keyStoredLabel")} {ai.has_api_key ? t("settings.keyStoredYes") : t("settings.keyStoredNo")}
                </span>
              </div>
            )}
            {hasRole("admin") && (
              <form onSubmit={handleSaveAi} className="mt-3 space-y-2.5">
                <div className="grid gap-2 sm:grid-cols-2">
                  <select
                    aria-label={t("settings.aiProviderLabel")}
                    value={aiProvider}
                    onChange={(e) =>
                      setAiProvider(e.target.value as "none" | "openai" | "anthropic" | "ollama")
                    }
                    className="rounded-xl border border-line-strong bg-card px-3 py-1.5 text-sm font-medium text-primary"
                  >
                    <option value="none">{t("settings.aiProviderNone")}</option>
                    <option value="openai">{t("settings.aiProviderOpenai")}</option>
                    <option value="anthropic">Anthropic</option>
                    <option value="ollama">{t("settings.aiProviderOllama")}</option>
                  </select>
                  <label htmlFor="settings-ai-model" className="sr-only">
                    {t("settings.aiModelLabel")}
                  </label>
                  <input
                    id="settings-ai-model"
                    placeholder={t("settings.aiModelPlaceholder")}
                    value={aiModel}
                    onChange={(e) => setAiModel(e.target.value)}
                    className="rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-sm focus:bg-card"
                  />
                </div>
                <label htmlFor="settings-ai-base-url" className="sr-only">
                  {t("settings.aiBaseUrlLabel")}
                </label>
                <input
                  id="settings-ai-base-url"
                  placeholder={t("settings.aiBaseUrlPlaceholder")}
                  value={aiBaseUrl}
                  onChange={(e) => setAiBaseUrl(e.target.value)}
                  className="w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-sm focus:bg-card"
                />
                {aiProvider !== "none" && aiProvider !== "ollama" && (
                  <>
                    <label htmlFor="settings-ai-api-key" className="sr-only">
                      {t("settings.aiApiKeyLabel")}
                    </label>
                    <input
                      id="settings-ai-api-key"
                      type="password"
                      placeholder={t("settings.aiApiKeyPlaceholder")}
                      value={aiApiKey}
                      onChange={(e) => setAiApiKey(e.target.value)}
                      className="w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-sm focus:bg-card"
                    />
                  </>
                )}
                <button
                  type="submit"
                  className="rounded-xl bg-action px-4 py-2 text-xs font-semibold text-action-text shadow-2xs transition hover:bg-action-hover"
                >
                  {t("settings.saveAiConfig")}
                </button>
              </form>
            )}
          </div>

          <div className="rounded-2xl border border-line bg-card p-5 shadow-card">
            <div className="flex items-center gap-2">
              <Shield className="h-4 w-4 text-accent-strong" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-primary">
                {t("settings.piiTesterHeading")}
              </h2>
            </div>
            <label htmlFor="settings-pii-sample" className="sr-only">
              {t("settings.piiSampleLabel")}
            </label>
            <textarea
              id="settings-pii-sample"
              rows={2}
              value={sampleText}
              placeholder={t("settings.piiSamplePlaceholder")}
              onChange={(e) => setSampleText(e.target.value)}
              className="mt-2.5 w-full rounded-xl border border-line-strong bg-surface-muted px-3 py-2 text-xs focus:bg-card"
            />
            <button
              type="button"
              disabled={!sampleText.trim()}
              onClick={handleRedactTest}
              className="mt-2 rounded-xl bg-action px-3.5 py-2 text-xs font-semibold text-action-text shadow-2xs transition hover:bg-action-hover disabled:opacity-60"
            >
              {t("settings.previewRedaction")}
            </button>
            {redactedOut && (
              <div className="mt-3 rounded-xl border border-line bg-navy-950 p-3 text-xs text-navy-100">
                <div className="font-mono leading-relaxed">{redactedOut.redacted_text}</div>
                <div className="mt-2 font-mono text-[11px] text-saffron-300">
                  {t("settings.detectedLabel")} {JSON.stringify(redactedOut.counts)}
                </div>
              </div>
            )}
          </div>
        </section>
      </div>

      <section className="mt-6 rounded-2xl border border-line bg-card p-5 shadow-card">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-base font-bold tracking-tight text-primary">
              {t("settings.auditHeading")}
            </h2>
            <p className="mt-0.5 text-xs text-muted">
              {t("settings.auditLedgerNote")}
            </p>
          </div>
          <div className="flex gap-2">
            <label htmlFor="settings-audit-filter" className="sr-only">
              {t("settings.auditFilterLabel")}
            </label>
            <input
              id="settings-audit-filter"
              placeholder={t("settings.auditFilterPlaceholder")}
              value={auditFilter}
              onChange={(e) => setAuditFilter(e.target.value)}
              className="w-60 sm:w-72 rounded-xl border border-line-strong bg-surface-muted px-3 py-1.5 text-xs focus:bg-card"
            />
            <button
              type="button"
              onClick={() => load(auditFilter)}
              className="rounded-xl border border-line bg-card px-3 py-1.5 text-xs font-semibold text-primary transition hover:bg-surface-muted"
            >
              {t("settings.filter")}
            </button>
          </div>
        </div>
        <div className="mt-3 overflow-x-auto">
          <table className="w-full text-left text-xs">
            <caption className="sr-only">{t("settings.auditHeading")}</caption>
            <thead className="border-b border-line text-[11px] font-bold uppercase tracking-wider text-muted">
              <tr>
                <th scope="col" className="py-2.5 pr-4">{t("settings.auditTimestamp")}</th>
                <th scope="col" className="py-2.5 pr-4">{t("settings.auditAction")}</th>
                <th scope="col" className="py-2.5 pr-4">{t("settings.auditActor")}</th>
                <th scope="col" className="py-2.5">{t("settings.auditTarget")}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line">
              {events.map((ev) => (
                <tr key={ev.id} className="hover:bg-surface-muted">
                  <td className="tabular-nums py-2.5 pr-4 text-muted">
                    {formatDateTime(currentLocale(), ev.at)}
                  </td>
                  <td className="py-2.5 pr-4">
                    <code className="rounded bg-surface-muted px-1.5 py-0.5 font-mono font-semibold text-primary">
                      {ev.action}
                    </code>
                  </td>
                  <td className="py-2.5 pr-4 font-medium text-primary">{ev.actor}</td>
                  <td className="py-2.5 font-mono text-muted">{ev.target}</td>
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
            className="w-full max-w-md space-y-4 rounded-2xl bg-card p-6 shadow-2xl"
          >
            <h2
              id="reset-password-dialog-title"
              className="text-lg font-extrabold tracking-tight text-primary"
            >
              {t("settings.resetPasswordTitle")}
            </h2>
            <p className="text-xs text-muted">
              {t("settings.resetPasswordHintBefore")} <strong>{resetTarget.email}</strong> {t("settings.resetPasswordHintAfter")}
            </p>
            <label htmlFor="settings-reset-password" className="sr-only">
              {t("settings.resetPasswordLabel").replace("{email}", () => resetTarget.email)}
            </label>
            <input
              id="settings-reset-password"
              type="password"
              required
              minLength={10}
              placeholder={t("settings.newPassword")}
              value={resetPasswordVal}
              onChange={(e) => setResetPasswordVal(e.target.value)}
              className="w-full rounded-xl border border-line-strong px-3.5 py-2 text-sm"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  setResetTarget(null);
                  setResetPasswordVal("");
                }}
                className="rounded-xl border border-line-strong px-4 py-2 text-xs font-semibold text-primary"
              >
                {t("settings.cancel")}
              </button>
              <button
                type="submit"
                className="rounded-xl bg-action px-4 py-2 text-xs font-semibold text-action-text hover:bg-action-hover"
              >
                {t("settings.setPassword")}
              </button>
            </div>
          </form>
        </div>
      )}
    </AppShell>
  );
}
