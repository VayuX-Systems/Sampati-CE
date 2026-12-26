"use client";

import React, { useEffect, useState } from "react";
import { useRouter } from "next/navigation";
import { ShieldCheck } from "lucide-react";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";

export default function LoginPage() {
  const router = useRouter();
  const { user, setSession } = useAuth();
  const [bootstrapped, setBootstrapped] = useState<boolean | null>(null);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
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
    <main className="flex min-h-screen items-center justify-center bg-navy-900 px-4 py-10">
      <div className="w-full max-w-md overflow-hidden rounded-2xl bg-white shadow-2xl">
        <div className="bg-navy-600 px-8 py-6 text-white">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 items-center justify-center rounded-lg bg-saffron-400 text-navy-900">
              <ShieldCheck className="h-6 w-6" aria-hidden="true" />
            </div>
            <div>
              <h1 className="text-xl font-bold leading-none">{t("brand.name")}</h1>
              <p className="mt-1 text-xs uppercase tracking-wider text-navy-200">
                {t("brand.edition")}
              </p>
            </div>
          </div>
          <div className="mt-4 h-1 w-12 rounded-full bg-saffron-400" aria-hidden="true" />
        </div>

        <form onSubmit={handleSubmit} className="space-y-4 px-8 py-6">
          <div>
            <h2 className="text-lg font-bold text-navy-900">
              {bootstrapped === false ? t("auth.bootstrapTitle") : t("auth.loginTitle")}
            </h2>
            <p className="mt-1 text-xs text-slate-500">
              {bootstrapped === false ? t("auth.bootstrapSubtitle") : t("auth.loginSubtitle")}
            </p>
          </div>

          {bootstrapped === false && (
            <>
              <div>
                <label htmlFor="orgName" className="block text-xs font-semibold text-navy-800">
                  {t("auth.orgName")}
                </label>
                <input
                  id="orgName"
                  required
                  placeholder="Enter legal organization name"
                  value={orgName}
                  onChange={(e) => setOrgName(e.target.value)}
                  className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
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
                    placeholder="e.g. India HQ"
                    value={entityName}
                    onChange={(e) => setEntityName(e.target.value)}
                    className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
                  />
                </div>
                <div>
                  <label htmlFor="industry" className="block text-xs font-semibold text-navy-800">
                    {t("auth.industry")}
                  </label>
                  <input
                    id="industry"
                    required
                    placeholder="e.g. SaaS, FinTech"
                    value={industry}
                    onChange={(e) => setIndustry(e.target.value)}
                    className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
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
                  value={fullName}
                  onChange={(e) => setFullName(e.target.value)}
                  className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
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
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
            />
          </div>

          <div>
            <label htmlFor="password" className="block text-xs font-semibold text-navy-800">
              {t("auth.password")}
            </label>
            <input
              id="password"
              type="password"
              required
              minLength={bootstrapped === false ? 10 : 1}
              autoComplete={bootstrapped === false ? "new-password" : "current-password"}
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
            />
          </div>

          {error && (
            <div role="alert" className="rounded-lg border border-red-200 bg-red-50 px-3 py-2 text-xs text-red-800">
              {error}
            </div>
          )}

          <button
            type="submit"
            disabled={submitting || bootstrapped === null}
            className="w-full rounded-lg bg-navy-600 px-4 py-2.5 text-sm font-semibold text-white transition hover:bg-navy-700 disabled:opacity-60"
          >
            {submitting
              ? "Please wait..."
              : bootstrapped === false
                ? t("auth.initialize")
                : t("auth.signIn")}
          </button>
        </form>
      </div>
    </main>
  );
}
