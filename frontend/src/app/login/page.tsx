"use client";

import React, { useEffect, useState } from "react";
import { useRouter } from "next/navigation";
import { Database, Eye, EyeOff, KeyRound, Lock, ShieldCheck } from "lucide-react";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";

export default function LoginPage() {
  const router = useRouter();
  const { user, setSession } = useAuth();
  const [bootstrapped, setBootstrapped] = useState<boolean | null>(null);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [fullName, setFullName] = useState("");
  const [orgName, setOrgName] = useState("");
  const [entityName, setEntityName] = useState("");
  const [industry, setIndustry] = useState("");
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

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setSubmitting(true);
    try {
      const resp = bootstrapped
        ? await api.login(email, password)
        : await api.bootstrap({
            org_name: orgName,
            entity_name: entityName,
            industry,
            admin_email: email,
            admin_name: fullName,
            admin_password: password,
          });
      setSession(resp.access_token, resp.user);
      router.replace("/");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Authentication failed");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <main className="security-grid-bg flex min-h-screen flex-col items-center justify-center bg-navy-950 px-4 py-10">
      <div className="w-full max-w-md overflow-hidden rounded-2xl border border-white/10 bg-white shadow-2xl">
        <div className="relative overflow-hidden bg-gradient-to-br from-navy-900 via-navy-800 to-navy-700 px-8 py-6 text-white">
          <div className="flex items-center gap-3.5">
            <div className="flex h-11 w-11 items-center justify-center rounded-xl bg-gradient-to-br from-saffron-300 to-saffron-500 text-navy-950 shadow-glow ring-1 ring-saffron-200/40">
              <ShieldCheck className="h-6 w-6" aria-hidden="true" />
            </div>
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
              <Database className="h-3 w-3 text-emerald-300" aria-hidden="true" />
              Embedded SQLite WAL
            </span>
            <span className="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-0.5">
              <Lock className="h-3 w-3 text-saffron-300" aria-hidden="true" />
              AES-256-GCM · Argon2id
            </span>
          </div>
        </div>

        <form onSubmit={handleSubmit} className="space-y-4 px-8 py-6">
          <div>
            {bootstrapped === false && (
              <div className="mb-2 inline-flex items-center gap-1.5 rounded-full border border-saffron-300 bg-saffron-50 px-2.5 py-0.5 text-[11px] font-bold uppercase tracking-wider text-saffron-700">
                First-Run Setup · Step 1 of 2
              </div>
            )}
            <h2 className="text-lg font-bold tracking-tight text-navy-900">
              {bootstrapped === false ? t("auth.bootstrapTitle") : t("auth.loginTitle")}
            </h2>
            <p className="mt-1 text-xs leading-relaxed text-slate-500">
              {bootstrapped === false ? t("auth.bootstrapSubtitle") : t("auth.loginSubtitle")}
            </p>
          </div>

          {bootstrapped === null ? (
            <div className="space-y-3 py-4">
              <div className="h-9 animate-pulse rounded-lg bg-slate-100" />
              <div className="h-9 animate-pulse rounded-lg bg-slate-100" />
              <div className="h-10 animate-pulse rounded-lg bg-navy-100/60" />
            </div>
          ) : (
            <>
              {bootstrapped === false && (
                <>
                  <div>
                    <label htmlFor="orgName" className="block text-xs font-semibold text-navy-800">
                      {t("auth.orgName")}
                    </label>
                    <input
                      id="orgName"
                      required
                      placeholder="Legal organization name"
                      value={orgName}
                      onChange={(e) => setOrgName(e.target.value)}
                      className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3.5 py-2 text-sm text-navy-900 transition focus:border-navy-500 focus:bg-white"
                    />
                  </div>
                  <div className="grid grid-cols-2 gap-3">
                    <div>
                      <label htmlFor="entityName" className="block text-xs font-semibold text-navy-800">
                        {t("auth.entityName")}
                      </label>
                      <input
                        id="entityName"
                        required
                        placeholder="Primary business entity"
                        value={entityName}
                        onChange={(e) => setEntityName(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3.5 py-2 text-sm text-navy-900 transition focus:border-navy-500 focus:bg-white"
                      />
                    </div>
                    <div>
                      <label htmlFor="industry" className="block text-xs font-semibold text-navy-800">
                        {t("auth.industry")}
                      </label>
                      <input
                        id="industry"
                        required
                        placeholder="FinTech, SaaS, Healthcare..."
                        value={industry}
                        onChange={(e) => setIndustry(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3.5 py-2 text-sm text-navy-900 transition focus:border-navy-500 focus:bg-white"
                      />
                    </div>
                  </div>
                  <div>
                    <label htmlFor="fullName" className="block text-xs font-semibold text-navy-800">
                      {t("auth.fullName")}
                    </label>
                    <input
                      id="fullName"
                      required
                      placeholder="Administrator full name"
                      value={fullName}
                      onChange={(e) => setFullName(e.target.value)}
                      className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3.5 py-2 text-sm text-navy-900 transition focus:border-navy-500 focus:bg-white"
                    />
                  </div>
                </>
              )}

              <div>
                <label htmlFor="email" className="block text-xs font-semibold text-navy-800">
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
                  className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3.5 py-2 text-sm text-navy-900 transition focus:border-navy-500 focus:bg-white"
                />
              </div>

              <div>
                <div className="flex items-center justify-between">
                  <label htmlFor="password" className="block text-xs font-semibold text-navy-800">
                    {t("auth.password")}
                  </label>
                  {bootstrapped === false && (
                    <span className="text-[11px] font-medium text-slate-500">
                      Min 10 characters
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
                      bootstrapped === false ? "Minimum 10 characters" : "Enter your password"
                    }
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    className="w-full rounded-xl border border-slate-300 bg-slate-50/50 py-2 pl-3.5 pr-10 text-sm text-navy-900 transition focus:border-navy-500 focus:bg-white"
                  />
                  <button
                    type="button"
                    onClick={() => setShowPassword((v) => !v)}
                    aria-label={showPassword ? "Hide password" : "Show password"}
                    className="absolute right-2.5 top-1/2 -translate-y-1/2 rounded p-1 text-slate-400 hover:text-navy-700"
                  >
                    {showPassword ? (
                      <EyeOff className="h-4 w-4" aria-hidden="true" />
                    ) : (
                      <Eye className="h-4 w-4" aria-hidden="true" />
                    )}
                  </button>
                </div>
              </div>

              {error && (
                <div
                  role="alert"
                  className="rounded-xl border border-rose-200 bg-rose-50 px-3.5 py-2.5 text-xs font-medium text-rose-800"
                >
                  {error}
                </div>
              )}

              <button
                type="submit"
                disabled={submitting}
                className="flex w-full items-center justify-center gap-2 rounded-xl bg-navy-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm transition hover:bg-navy-700 disabled:opacity-60"
              >
                <KeyRound className="h-4 w-4 text-saffron-300" aria-hidden="true" />
                {submitting
                  ? "Please wait..."
                  : bootstrapped === false
                    ? t("auth.initialize")
                    : t("auth.signIn")}
              </button>
            </>
          )}
        </form>
      </div>

      <p className="mt-6 text-center text-xs text-navy-200/80">
        Sampati Community Edition · AGPL-3.0 · Local-First Compliance Engine
      </p>
    </main>
  );
}
