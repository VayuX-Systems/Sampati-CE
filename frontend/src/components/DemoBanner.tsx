"use client";

import React, { useEffect, useState } from "react";
import Link from "next/link";
import { ArrowRight, FlaskConical, LogOut, RotateCcw, Trash2, X } from "lucide-react";
import { t } from "@/i18n";
import { useAuth } from "@/lib/auth-context";
import { DEMO_GUIDE_KEY } from "@/lib/workspace";

/** Shown on every page while the demo workspace is open. */
export function DemoBanner() {
  const { demo, hasRole, resetDemo, removeDemo, exitDemo } = useAuth();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (!demo) return null;

  const run = async (confirmKey: string, action: () => Promise<void>) => {
    if (!window.confirm(t(confirmKey))) return;
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Demo action failed");
      setBusy(false);
    }
  };

  return (
    <div
      role="region"
      aria-label={t("demo.bannerTitle")}
      data-testid="demo-banner"
      className="z-20 border-b border-violet-900 bg-violet-700 px-4 py-2.5 text-white sm:px-8 lg:sticky lg:top-0"
    >
      <div className="mx-auto flex max-w-6xl flex-col items-stretch gap-x-4 gap-y-2 sm:flex-row sm:flex-wrap sm:items-center">
        <div className="flex w-full min-w-0 flex-1 items-start gap-2.5">
          <span className="mt-0.5 inline-flex shrink-0 items-center gap-1 rounded bg-white px-1.5 py-0.5 text-[10px] font-extrabold uppercase tracking-widest text-violet-800">
            <FlaskConical className="h-3 w-3" aria-hidden="true" />
            {t("demo.badge")}
          </span>
          <p className="min-w-0 flex-1 text-xs leading-relaxed text-violet-50">
            <span className="font-bold text-white">{t("demo.bannerTitle")}.</span>{" "}
            {t("demo.bannerBody")}
          </p>
        </div>
        <div className="flex w-full flex-wrap items-center gap-2 sm:w-auto lg:shrink-0">
          {hasRole("editor") && (
            <>
              <button
                type="button"
                disabled={busy}
                onClick={() => run("demo.confirmReset", resetDemo)}
                className="inline-flex items-center gap-1.5 rounded-lg border border-white/30 px-2.5 py-1 text-xs font-semibold text-white transition hover:bg-white/10 disabled:opacity-60"
              >
                <RotateCcw className={`h-3.5 w-3.5 ${busy ? "animate-spin" : ""}`} aria-hidden="true" />
                {t("demo.reset")}
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => run("demo.confirmRemove", removeDemo)}
                className="inline-flex items-center gap-1.5 rounded-lg border border-white/30 px-2.5 py-1 text-xs font-semibold text-white transition hover:bg-white/10 disabled:opacity-60"
              >
                <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                {t("demo.remove")}
              </button>
            </>
          )}
          <button
            type="button"
            disabled={busy}
            onClick={exitDemo}
            className="inline-flex items-center gap-1.5 rounded-lg bg-white px-2.5 py-1 text-xs font-bold text-violet-800 transition hover:bg-violet-50 disabled:opacity-60"
          >
            <LogOut className="h-3.5 w-3.5" aria-hidden="true" />
            {t("demo.exit")}
          </button>
        </div>
      </div>
      {error && (
        <div role="alert" className="mx-auto mt-2 max-w-6xl text-xs font-semibold text-white">
          {error}
        </div>
      )}
    </div>
  );
}

/** The three stops of the demo: posture, a failing control, the export. */
export function DemoGuide() {
  const { demo } = useAuth();
  const [dismissed, setDismissed] = useState(true);

  useEffect(() => {
    setDismissed(window.localStorage.getItem(DEMO_GUIDE_KEY) === "1");
  }, []);

  if (!demo || dismissed) return null;

  const dismiss = () => {
    window.localStorage.setItem(DEMO_GUIDE_KEY, "1");
    setDismissed(true);
  };

  return (
    <section
      aria-label={t("demo.guideTitle")}
      data-testid="demo-guide"
      className="mb-6 rounded-2xl border border-violet-200 bg-violet-50 p-4"
    >
      <div className="flex items-center justify-between gap-3">
        <h2 className="text-sm font-bold tracking-tight text-violet-900">{t("demo.guideTitle")}</h2>
        <button
          type="button"
          onClick={dismiss}
          className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-semibold text-violet-800 hover:bg-violet-100"
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
          {t("demo.guideDismiss")}
        </button>
      </div>
      <ol className="mt-3 grid gap-3 md:grid-cols-3">
        <li className="rounded-xl border border-violet-200 bg-white p-3">
          <div className="text-xs font-bold text-navy-900">{t("demo.guidePostureTitle")}</div>
          <p className="mt-1 text-xs leading-relaxed text-slate-600">{t("demo.guidePostureBody")}</p>
        </li>
        <li className="rounded-xl border border-violet-200 bg-white p-3">
          <div className="text-xs font-bold text-navy-900">{t("demo.guideFailingTitle")}</div>
          <p className="mt-1 text-xs leading-relaxed text-slate-600">{t("demo.guideFailingBody")}</p>
          <Link
            href="/findings?status=fail"
            className="mt-2 inline-flex items-center gap-1 text-xs font-bold text-violet-800 hover:underline"
          >
            {t("demo.guideFailingLink")}
            <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
          </Link>
        </li>
        <li className="rounded-xl border border-violet-200 bg-white p-3">
          <div className="text-xs font-bold text-navy-900">{t("demo.guideExportTitle")}</div>
          <p className="mt-1 text-xs leading-relaxed text-slate-600">{t("demo.guideExportBody")}</p>
          <Link
            href="/exports"
            className="mt-2 inline-flex items-center gap-1 text-xs font-bold text-violet-800 hover:underline"
          >
            {t("demo.guideExportLink")}
            <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
          </Link>
        </li>
      </ol>
    </section>
  );
}

/** Entry point into the demo, for the sign-in screen and the sidebar. */
export function ExploreDemoButton({
  variant,
  bootstrapToken,
}: {
  variant: "light" | "dark";
  bootstrapToken?: string;
}) {
  const { demo, demoAvailable, enterDemo } = useAuth();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (demo || !demoAvailable) return null;

  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      await enterDemo(bootstrapToken);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not start the demo");
      setBusy(false);
    }
  };

  const dark = variant === "dark";
  return (
    <div>
      <button
        type="button"
        disabled={busy}
        onClick={start}
        data-testid="explore-demo"
        className={
          dark
            ? "flex w-full items-center justify-center gap-2 rounded-xl border border-violet-300/40 bg-violet-500/20 px-3 py-2 text-xs font-semibold text-violet-100 transition hover:bg-violet-500/30 disabled:opacity-60"
            : "flex w-full items-center justify-center gap-2 rounded-xl border border-violet-300 bg-violet-50 px-4 py-2.5 text-sm font-semibold text-violet-800 transition hover:bg-violet-100 disabled:opacity-60"
        }
      >
        <FlaskConical className="h-4 w-4" aria-hidden="true" />
        {busy ? t("demo.starting") : t("demo.explore")}
      </button>
      {!dark && (
        <p className="mt-1.5 text-center text-[11px] leading-relaxed text-slate-500">
          {t("demo.exploreHint")}
        </p>
      )}
      {error && (
        <div
          role="alert"
          className={`mt-1.5 text-[11px] font-medium ${dark ? "text-rose-200" : "text-rose-700"}`}
        >
          {error}
        </div>
      )}
    </div>
  );
}
