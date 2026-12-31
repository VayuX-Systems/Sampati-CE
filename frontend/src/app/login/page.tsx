"use client";

import React, { useEffect, useState } from "react";
import { useRouter } from "next/navigation";
import { Database, Eye, EyeOff, KeyRound, Lock } from "lucide-react";
import { ExploreDemoButton } from "@/components/DemoBanner";
import { BrandMark } from "@/components/BrandMark";
import { ThemeSelect } from "@/components/ThemeSelect";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";

export default function LoginPage() {
  const router = useRouter();
  const { user, setSession } = useAuth();
  const [bootstrapped, setBootstrapped] = useState<boolean | null>(null);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [fullName, setFullName] = useState("");
  const [orgName, setOrgName] = useState("");
  const [entityName, setEntityName] = useState("");
  const [industry, setIndustry] = useState("");
  const [bootstrapToken, setBootstrapToken] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (user) {
      router.replace("/");
      return;
    }
    api
      .authStatus()
      .then((s) => setBootstrapped(s.bootstrapped))
      .catch(() => setBootstrapped(true));
  }, [user, router]);

  // Strength is a hint, not a gate: the server enforces the minimum
  // length, and a long passphrase should not be blocked for lacking a
  // symbol. The confirmation field is what prevents lockout typos.
  const passwordScore =
    (password.length >= 10 ? 1 : 0) +
    (password.length >= 14 ? 1 : 0) +
    (/[a-z]/.test(password) && /[A-Z]/.test(password) ? 1 : 0) +
    (/[0-9]/.test(password) ? 1 : 0) +
    (/[^A-Za-z0-9]/.test(password) ? 1 : 0);
  const passwordStrength =
    password.length === 0
      ? null
      : passwordScore <= 1
        ? t("auth.passwordStrengthWeak")
        : passwordScore === 2
          ? t("auth.passwordStrengthFair")
          : passwordScore <= 4
            ? t("auth.passwordStrengthGood")
            : t("auth.passwordStrengthStrong");

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (bootstrapped === false && password !== confirmPassword) {
      setError(t("auth.passwordMismatch"));
      return;
    }
    setSubmitting(true);
    try {
      const resp = bootstrapped
        ? await api.login(email, password)
        : await api.bootstrap(
            {
              org_name: orgName,
              entity_name: entityName,
              industry,
              admin_email: email,
              admin_name: fullName,
              admin_password: password,
            },
            bootstrapToken || undefined
          );
      setSession(resp.access_token, resp.user);
      router.replace("/");
    } catch (err) {
      setError(err instanceof Error ? err.message : t("auth.authenticationFailed"));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <main className="security-grid-bg relative flex min-h-screen flex-col items-center justify-center bg-navy-950 px-4 py-10">
      <div className="absolute right-4 top-4">
        <ThemeSelect variant="login" />
      </div>
      <div className="w-full max-w-md overflow-hidden rounded-2xl border border-white/10 bg-card shadow-2xl">
        <div className="relative overflow-hidden bg-gradient-to-br from-navy-900 via-navy-800 to-navy-700 px-8 py-6 text-white">
          <div className="flex items-center gap-3.5">
            <BrandMark className="h-11 w-11 shrink-0 shadow-glow" />
            <div>
              <h1 className="text-xl font-extrabold leading-none tracking-tight">
                {t("brand.name")}
              </h1>
              <p className="mt-1.5 inline-flex rounded bg-white/10 px-1.5 py-0.5 text-[10px] font-bold uppercase tracking-widest text-saffron-300">
                {t("brand.edition")}
              </p>
            </div>
          </div>

          <div className="mt-4 flex flex-wrap items-center gap-2 text-[11px] text-navy-100">
            <span className="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-0.5">
              <Database className="h-3 w-3 text-saffron-300" aria-hidden="true" />
              {t("auth.embeddedStorage")}
            </span>
            <span className="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-0.5">
              <Lock className="h-3 w-3 text-saffron-300" aria-hidden="true" />
              {t("auth.encryptedAtRest")}
            </span>
          </div>
        </div>

        <form onSubmit={handleSubmit} className="space-y-4 px-8 py-6">
          <div>
            {bootstrapped === false && (
              <div className="mb-2 inline-flex items-center gap-1.5 rounded-full border border-accent-line bg-accent-soft px-2.5 py-0.5 text-[11px] font-bold uppercase tracking-wider text-accent-strong">
                {t("auth.firstRunStep")}
              </div>
            )}
            <h2 className="text-lg font-bold tracking-tight text-primary">
              {bootstrapped === false ? t("auth.bootstrapTitle") : t("auth.loginTitle")}
            </h2>
            <p className="mt-1 text-xs leading-relaxed text-muted">
              {bootstrapped === false ? t("auth.bootstrapSubtitle") : t("auth.loginSubtitle")}
            </p>
          </div>

          {bootstrapped === null ? (
            <div className="space-y-3 py-4">
              <div className="h-9 animate-pulse rounded-lg bg-surface-muted" />
              <div className="h-9 animate-pulse rounded-lg bg-surface-muted" />
              <div className="h-10 animate-pulse rounded-lg bg-surface-strong" />
            </div>
          ) : (
            <>
              {bootstrapped === false && (
                <>
                  <div>
                    <label htmlFor="orgName" className="block text-xs font-semibold text-primary">
                      {t("auth.orgName")}
                    </label>
                    <input
                      id="orgName"
                      required
                      placeholder={t("auth.orgNamePlaceholder")}
                      value={orgName}
                      onChange={(e) => setOrgName(e.target.value)}
                      className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                    />
                  </div>
                  <div className="grid grid-cols-2 gap-3">
                    <div>
                      <label htmlFor="entityName" className="block text-xs font-semibold text-primary">
                        {t("auth.entityName")}
                      </label>
                      <input
                        id="entityName"
                        required
                        placeholder={t("auth.entityNamePlaceholder")}
                        value={entityName}
                        onChange={(e) => setEntityName(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                      />
                    </div>
                    <div>
                      <label htmlFor="industry" className="block text-xs font-semibold text-primary">
                        {t("auth.industry")}
                      </label>
                      <input
                        id="industry"
                        required
                        placeholder={t("auth.industryPlaceholder")}
                        value={industry}
                        onChange={(e) => setIndustry(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                      />
                    </div>
                  </div>
                  <div>
                    <label htmlFor="fullName" className="block text-xs font-semibold text-primary">
                      {t("auth.fullName")}
                    </label>
                    <input
                      id="fullName"
                      required
                      placeholder={t("auth.fullNamePlaceholder")}
                      value={fullName}
                      onChange={(e) => setFullName(e.target.value)}
                      className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                    />
                  </div>
                  <div>
                    <label
                      htmlFor="bootstrapToken"
                      className="block text-xs font-semibold text-primary"
                    >
                      {t("auth.bootstrapToken")}
                    </label>
                    <input
                      id="bootstrapToken"
                      type="password"
                      autoComplete="off"
                      placeholder={t("auth.bootstrapTokenPlaceholder")}
                      value={bootstrapToken}
                      onChange={(e) => setBootstrapToken(e.target.value)}
                      className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                    />
                    <p className="mt-1 text-[11px] leading-relaxed text-muted">
                      {t("auth.bootstrapTokenHint")}
                    </p>
                  </div>
                </>
              )}

              <div>
                <label htmlFor="email" className="block text-xs font-semibold text-primary">
                  {t("auth.email")}
                </label>
                <input
                  id="email"
                  type="email"
                  required
                  autoComplete="email"
                  placeholder="admin@company.in"
                  value={email}
                  onChange={(e) => setEmail(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                />
              </div>

              <div>
                <div className="flex items-center justify-between">
                  <label htmlFor="password" className="block text-xs font-semibold text-primary">
                    {t("auth.password")}
                  </label>
                  {bootstrapped === false && (
                    <span className="text-[11px] font-medium text-muted">
                      {t("auth.minPasswordHint")}
                    </span>
                  )}
                </div>
                <div className="relative mt-1">
                  <input
                    id="password"
                    type={showPassword ? "text" : "password"}
                    required
                    minLength={bootstrapped === false ? 10 : 1}
                    autoComplete={bootstrapped === false ? "new-password" : "current-password"}
                    placeholder={
                      bootstrapped === false ? t("auth.newPasswordPlaceholder") : t("auth.passwordPlaceholder")
                    }
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    className="w-full rounded-xl border border-line-strong bg-surface-muted py-2 pl-3.5 pr-10 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                  />
                  <button
                    type="button"
                    onClick={() => setShowPassword((v) => !v)}
                    aria-label={showPassword ? t("auth.hidePassword") : t("auth.showPassword")}
                    className="absolute right-2.5 top-1/2 -translate-y-1/2 rounded p-1 text-faint hover:text-primary"
                  >
                    {showPassword ? (
                      <EyeOff className="h-4 w-4" aria-hidden="true" />
                    ) : (
                      <Eye className="h-4 w-4" aria-hidden="true" />
                    )}
                  </button>
                </div>
              </div>

              {bootstrapped === false && (
                <>
                  <p className="text-[11px] leading-relaxed text-muted">
                    {t("auth.passwordStrengthHint")}
                    {passwordStrength && (
                      <span className="font-semibold text-primary">
                        {" "}
                        {passwordStrength}
                      </span>
                    )}
                  </p>
                  <div>
                    <label
                      htmlFor="confirmPassword"
                      className="block text-xs font-semibold text-primary"
                    >
                      {t("auth.confirmPassword")}
                    </label>
                    <input
                      id="confirmPassword"
                      type={showPassword ? "text" : "password"}
                      required
                      minLength={10}
                      autoComplete="new-password"
                      placeholder={t("auth.confirmPasswordPlaceholder")}
                      value={confirmPassword}
                      onChange={(e) => setConfirmPassword(e.target.value)}
                      className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                    />
                  </div>
                </>
              )}

              {bootstrapped === true && (
                <p className="text-[11px] leading-relaxed text-muted">
                  {t("auth.forgotPasswordHint")}
                </p>
              )}

              {error && (
                <div
                  role="alert"
                  className="rounded-xl border border-danger-line bg-danger-soft px-3.5 py-2.5 text-xs font-medium text-danger-strong"
                >
                  {error}
                </div>
              )}

              <button
                type="submit"
                disabled={submitting}
                className="flex w-full items-center justify-center gap-2 rounded-xl bg-action px-4 py-2.5 text-sm font-semibold text-action-text shadow-sm transition hover:bg-action-hover disabled:opacity-60"
              >
                <KeyRound className="h-4 w-4 text-saffron-300" aria-hidden="true" />
                {submitting
                  ? t("auth.pleaseWait")
                  : bootstrapped === false
                    ? t("auth.initialize")
                    : t("auth.signIn")}
              </button>

              {bootstrapped === false && (
                <div className="border-t border-line pt-4">
                  <ExploreDemoButton variant="light" bootstrapToken={bootstrapToken} />
                </div>
              )}
            </>
          )}
        </form>
      </div>

      <p className="mt-6 text-center text-xs text-navy-200/80">
        {t("auth.footer")}
      </p>
    </main>
  );
}
