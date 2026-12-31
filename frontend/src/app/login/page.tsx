"use client";

import React, { useEffect, useRef, useState } from "react";
import { useRouter } from "next/navigation";
import { Database, Eye, EyeOff, KeyRound, Lock } from "lucide-react";
import { ExploreDemoButton } from "@/components/DemoBanner";
import { EnterpriseUpgradeLink } from "@/components/EnterpriseUpgrade";
import { BrandMark } from "@/components/BrandMark";
import { ThemeSelect } from "@/components/ThemeSelect";
import { t } from "@/i18n";
import { ApiError, api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import { safeReturnTo, takeReturnTo } from "@/lib/session";

/** The page to return to after sign-in, from ?next= or the expiry note. */
function returnTarget(): string {
  if (typeof window !== "undefined") {
    const next = new URLSearchParams(window.location.search).get("next");
    const safe = safeReturnTo(next);
    if (safe) return safe;
  }
  return takeReturnTo() ?? "/";
}

function hasReturnTarget(): boolean {
  if (typeof window === "undefined") return false;
  const next = new URLSearchParams(window.location.search).get("next");
  return safeReturnTo(next) !== null;
}

/**
 * A failed fetch (backend down) or a 502/503/504 from a proxy in front
 * of it means the server cannot answer at all. That is different from
 * a wrong password, and the page must say so instead of pretending
 * sign-in is available (#141).
 */
function isBackendUnavailable(err: unknown): boolean {
  if (err instanceof ApiError) {
    return err.status === 502 || err.status === 503 || err.status === 504;
  }
  return err instanceof TypeError;
}

export default function LoginPage() {
  const router = useRouter();
  const { user, setSession } = useAuth();
  const [bootstrapped, setBootstrapped] = useState<boolean | null>(null);
  const [backendUnavailable, setBackendUnavailable] = useState(false);
  const [checkingServer, setCheckingServer] = useState(false);
  const [returning, setReturning] = useState(false);
  const [email, setEmail] = useState("");
  const [confirmEmail, setConfirmEmail] = useState("");
  const [password, setPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [fullName, setFullName] = useState("");
  const [orgName, setOrgName] = useState("");
  const [entityName, setEntityName] = useState("");
  const [industry, setIndustry] = useState("");
  const [country, setCountry] = useState("IN");
  const [bootstrapToken, setBootstrapToken] = useState("");
  const [availableFrameworks, setAvailableFrameworks] = useState<string[]>([]);
  const [focusFramework, setFocusFramework] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  // Resolve the return page once: reading it consumes the stored
  // value, and both the submit handler and the signed-in effect
  // redirect, so they must agree on the same target.
  const targetRef = useRef<string | null>(null);
  const resolveTarget = () => {
    if (targetRef.current === null) targetRef.current = returnTarget();
    return targetRef.current;
  };

  const checkServer = React.useCallback(async () => {
    setCheckingServer(true);
    try {
      const s = await api.authStatus();
      setBootstrapped(s.bootstrapped);
      setAvailableFrameworks(s.available_frameworks || []);
      setBackendUnavailable(false);
    } catch {
      // Never guess: if the backend cannot answer, say so and offer a
      // retry instead of showing a sign-in form that cannot work.
      setBackendUnavailable(true);
    } finally {
      setCheckingServer(false);
    }
  }, []);

  useEffect(() => {
    if (user) {
      router.replace(resolveTarget());
      return;
    }
    setReturning(hasReturnTarget());
    void checkServer();
  }, [user, router, checkServer]);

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
    if (bootstrapped === false && email.trim().toLowerCase() !== confirmEmail.trim().toLowerCase()) {
      setError(t("auth.emailMismatch"));
      return;
    }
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
              country: country.trim().toUpperCase(),
              focus_framework: focusFramework || undefined,
              admin_email: email,
              admin_name: fullName,
              admin_password: password,
            },
            bootstrapToken || undefined
          );
      setSession(resp.user, resp.session_expires_at);
      router.replace(resolveTarget());
    } catch (err) {
      if (isBackendUnavailable(err)) {
        setBackendUnavailable(true);
      } else {
        setError(err instanceof Error ? err.message : t("auth.authenticationFailed"));
      }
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
              {backendUnavailable
                ? t("auth.backendUnavailableTitle")
                : bootstrapped === false
                  ? t("auth.bootstrapTitle")
                  : t("auth.loginTitle")}
            </h2>
            <p className="mt-1 text-xs leading-relaxed text-muted">
              {backendUnavailable
                ? t("auth.backendUnavailableBody")
                : bootstrapped === false
                  ? t("auth.bootstrapSubtitle")
                  : t("auth.loginSubtitle")}
            </p>
            {!backendUnavailable && returning && bootstrapped === true && (
              <p className="mt-1 text-xs leading-relaxed text-muted">
                {t("auth.returningToNote")}
              </p>
            )}
          </div>

          {backendUnavailable ? (
            <div role="alert" className="space-y-3 py-2">
              <button
                type="button"
                disabled={checkingServer}
                onClick={() => void checkServer()}
                className="flex w-full items-center justify-center gap-2 rounded-xl bg-action px-4 py-2.5 text-sm font-semibold text-action-text shadow-sm transition hover:bg-action-hover disabled:opacity-60"
              >
                {checkingServer ? t("auth.checkingServer") : t("auth.retry")}
              </button>
            </div>
          ) : bootstrapped === null ? (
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
                      aria-describedby="orgNameHint"
                      className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                    />
                    <p id="orgNameHint" className="mt-1 text-[11px] leading-relaxed text-muted">
                      {t("auth.orgNameHint")}
                    </p>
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
                        aria-describedby="entityNameHint"
                        className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                      />
                      <p id="entityNameHint" className="mt-1 text-[11px] leading-relaxed text-muted">
                        {t("auth.entityNameHint")}
                      </p>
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
                        aria-describedby="industryHint"
                        className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                      />
                      <p id="industryHint" className="mt-1 text-[11px] leading-relaxed text-muted">
                        {t("auth.industryHint")}
                      </p>
                    </div>
                  </div>
                  <div>
                    <label htmlFor="country" className="block text-xs font-semibold text-primary">
                      {t("auth.country")}
                    </label>
                    <input
                      id="country"
                      required
                      minLength={2}
                      maxLength={2}
                      pattern="[A-Za-z]{2}"
                      autoComplete="country"
                      placeholder={t("auth.countryPlaceholder")}
                      value={country}
                      onChange={(e) => setCountry(e.target.value.toUpperCase())}
                      aria-describedby="countryHint"
                      className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm uppercase text-primary transition focus:border-navy-500 focus:bg-card"
                    />
                    <p id="countryHint" className="mt-1 text-[11px] leading-relaxed text-muted">
                      {t("auth.countryHint")}
                    </p>
                  </div>
                  {availableFrameworks.length > 0 && (
                    <div>
                      <label htmlFor="focusFramework" className="block text-xs font-semibold text-primary">
                        {t("auth.focusFramework")}
                      </label>
                      <select
                        id="focusFramework"
                        value={focusFramework}
                        onChange={(e) => setFocusFramework(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                      >
                        <option value="">{t("auth.focusFrameworkNone")}</option>
                        {availableFrameworks.map((fw) => (
                          <option key={fw} value={fw}>
                            {fw}
                          </option>
                        ))}
                      </select>
                      <p className="mt-1 text-[11px] leading-relaxed text-muted">
                        {t("auth.focusFrameworkHint")}
                      </p>
                    </div>
                  )}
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
                      aria-describedby="fullNameHint"
                      className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                    />
                    <p id="fullNameHint" className="mt-1 text-[11px] leading-relaxed text-muted">
                      {t("auth.fullNameHint")}
                    </p>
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
                  aria-describedby={bootstrapped === false ? "emailHint" : undefined}
                  className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                />
                {bootstrapped === false && (
                  <p id="emailHint" className="mt-1 text-[11px] leading-relaxed text-muted">
                    {t("auth.emailHint")}
                  </p>
                )}
              </div>

              {bootstrapped === false && (
                <div>
                  <label htmlFor="confirmEmail" className="block text-xs font-semibold text-primary">
                    {t("auth.confirmEmail")}
                  </label>
                  <input
                    id="confirmEmail"
                    type="email"
                    required
                    autoComplete="email"
                    placeholder={t("auth.confirmEmailPlaceholder")}
                    value={confirmEmail}
                    onChange={(e) => setConfirmEmail(e.target.value)}
                    className="mt-1 w-full rounded-xl border border-line-strong bg-surface-muted px-3.5 py-2 text-sm text-primary transition focus:border-navy-500 focus:bg-card"
                  />
                </div>
              )}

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

      <p className="mt-6 text-center text-xs leading-relaxed text-navy-200/80">
        {t("enterprise.loginNote")}{" "}
        <EnterpriseUpgradeLink
          surface="login"
          className="inline-flex items-center gap-1 font-bold text-saffron-300 hover:underline"
        />
      </p>
      <p className="mt-2 text-center text-xs text-navy-200/80">
        {t("auth.footer")}
      </p>
    </main>
  );
}
