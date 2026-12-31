"use client";

import React, { useEffect, useState } from "react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import {
  BookOpenCheck,
  Compass,
  Download,
  FileCheck2,
  LayoutDashboard,
  Layers,
  Lock,
  LogOut,
  Menu,
  PlugZap,
  Settings,
  ShieldAlert,
  X,
} from "lucide-react";
import { DemoBanner, DemoGuide, ExploreDemoButton } from "@/components/DemoBanner";
import { BrandMark } from "@/components/BrandMark";
import { ThemeSelect } from "@/components/ThemeSelect";
import { t } from "@/i18n";
import { CATALOGUE_LOCALES, LOCALE_COOKIE, currentLocale } from "@/i18n/locale";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import { useDialogFocus } from "@/lib/use-dialog-focus";

const NAV_ITEMS = [
  { href: "/", labelKey: "nav.overview", icon: LayoutDashboard },
  { href: "/findings", labelKey: "nav.findings", icon: ShieldAlert },
  { href: "/common-controls", labelKey: "nav.commonControls", icon: Layers },
  { href: "/controls", labelKey: "nav.controls", icon: BookOpenCheck },
  { href: "/applicability", labelKey: "nav.applicability", icon: Compass },
  { href: "/plugins", labelKey: "nav.plugins", icon: PlugZap },
  { href: "/evidence", labelKey: "nav.evidence", icon: FileCheck2 },
  { href: "/exports", labelKey: "nav.exports", icon: Download },
  { href: "/settings", labelKey: "nav.settings", icon: Settings },
];

function initialsFrom(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return "U";
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return `${parts[0][0]}${parts[parts.length - 1][0]}`.toUpperCase();
}

export function AppShell({ children }: { children: React.ReactNode }) {
  const pathname = usePathname();
  const { user, loading, logout, demo } = useAuth();
  const [mobileOpen, setMobileOpen] = useState(false);
  const [entityName, setEntityName] = useState<string | null>(null);

  // Community Edition is single-entity: the Active client switcher at
  // the top of the sidebar is frozen on this entity. Enterprise Edition
  // injects its client list into this same control (ee-nav.js) and
  // enables switching between clients under one license.
  useEffect(() => {
    let cancelled = false;
    api.overview()
      .then((data) => { if (!cancelled) setEntityName(data.entity_name); })
      .catch(() => { if (!cancelled) setEntityName(null); });
    return () => { cancelled = true; };
  }, []);
  const mobileDrawerRef = useDialogFocus(mobileOpen, () => setMobileOpen(false));

  if (loading || !user) {
    return (
      <div
        role="status"
        aria-live="polite"
        className="surface-ambient flex min-h-screen flex-col items-center justify-center bg-surface px-4 text-primary"
      >
        <BrandMark className="h-11 w-11 animate-pulse shadow-md" tone="auto" />
        <div className="mt-3 text-sm font-semibold tracking-tight text-primary">
          {t("brand.name")}
        </div>
        <div className="mt-1 text-xs text-muted">
          {loading ? t("appShell.verifyingSession") : t("appShell.redirectingToSignIn")}
        </div>
      </div>
    );
  }

  const sidebarContent = (
    <div className="flex h-full flex-col bg-gradient-to-b from-navy-950 via-navy-900 to-navy-800 text-white">
      <div className="border-b border-white/10 px-5 py-5">
        <div className="flex items-center justify-between">
          <Link href="/" className="group flex items-center gap-3">
            <BrandMark className="h-10 w-10 shrink-0 shadow-glow transition group-hover:scale-105" />
            <div>
              <div className="text-lg font-extrabold leading-none tracking-tight text-white">
                {t("brand.name")}
              </div>
              <div className="mt-1.5 inline-flex items-center gap-1 rounded bg-white/10 px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-widest text-saffron-300">
                {t("brand.edition")}
              </div>
              {demo && (
                <div className="ml-1.5 mt-1.5 inline-flex items-center rounded bg-saffron-400 px-1.5 py-0.5 text-[10px] font-extrabold uppercase tracking-widest text-white">
                  {t("demo.badge")}
                </div>
              )}
            </div>
          </Link>
          <button
            type="button"
            onClick={() => setMobileOpen(false)}
            aria-label={t("appShell.closeNavigationMenu")}
            className="rounded-lg p-1.5 text-navy-200 hover:bg-white/10 lg:hidden"
          >
            <X className="h-5 w-5" aria-hidden="true" />
          </button>
        </div>

        <div className="mt-4" data-ee-client-wrap>
          <label htmlFor="active-client-select" className="mb-1 block text-[10px] font-bold uppercase tracking-widest text-navy-300">
            {t("appShell.activeClient")}
          </label>
          <div className="relative">
            <select
              id="active-client-select"
              data-ee-client-select
              disabled
              title={t("appShell.singleEntityHint")}
              className="w-full appearance-none truncate rounded-lg border border-white/15 bg-white/5 px-2.5 py-2 pr-8 text-[13px] font-semibold text-white disabled:cursor-not-allowed disabled:opacity-90"
            >
              <option value="">{entityName ?? t("appShell.loadingClient")}</option>
            </select>
            <Lock className="pointer-events-none absolute right-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-navy-300" data-ee-client-lock aria-hidden="true" />
          </div>
        </div>
      </div>

      <nav aria-label={t("appShell.primaryNavigation")} className="flex-1 space-y-1 overflow-y-auto px-3 py-4">
        {NAV_ITEMS.map(({ href, labelKey, icon: Icon }) => {
          const active = href === "/" ? pathname === "/" : pathname.startsWith(href);
          return (
            <Link
              key={href}
              href={href}
              onClick={() => setMobileOpen(false)}
              aria-current={active ? "page" : undefined}
              className={`group relative flex items-center gap-3 rounded-xl px-3.5 py-2.5 text-sm font-medium transition-all ${
                active
                  ? "bg-white/12 font-semibold text-white shadow-sm ring-1 ring-saffron-400/40"
                  : "text-navy-200 hover:bg-white/10 hover:text-white"
              }`}
            >
              {active && (
                <span
                  className="absolute left-0 top-2 bottom-2 w-1 rounded-r-full bg-saffron-400"
                  aria-hidden="true"
                />
              )}
              <Icon
                className={`h-4 w-4 transition ${
                  active ? "text-saffron-400" : "text-navy-300 group-hover:text-white"
                }`}
                aria-hidden="true"
              />
              <span>{t(labelKey)}</span>
            </Link>
          );
        })}
      </nav>

      <div className="border-t border-white/10 bg-black/20 p-4">
        <div className="mb-3 flex items-center gap-3">
          <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-white/10 text-xs font-bold text-saffron-300 ring-1 ring-white/15">
            {initialsFrom(user.full_name)}
          </div>
          <div className="min-w-0 flex-1">
            <div className="truncate text-sm font-semibold text-white">{user.full_name}</div>
            <div className="flex items-center gap-1.5 text-[11px] text-navy-200">
              <span className="truncate">{user.email}</span>
              <span className="shrink-0 rounded bg-saffron-400/20 px-1.5 py-0.5 text-[9px] font-bold uppercase tracking-wider text-saffron-300">
                {user.role}
              </span>
            </div>
          </div>
        </div>
        <div className="mb-2 empty:hidden">
          <ExploreDemoButton variant="dark" />
        </div>
        <div className="mb-2">
          <ThemeSelect />
        </div>
        <div className="mb-2">
          <label htmlFor="locale-select" className="mb-1 block text-[11px] font-medium text-navy-200">
            {t("language.label")}
          </label>
          <select
            id="locale-select"
            value={CATALOGUE_LOCALES.includes(currentLocale() as (typeof CATALOGUE_LOCALES)[number]) ? currentLocale() : "en"}
            onChange={(event) => {
              document.cookie = `${LOCALE_COOKIE}=${encodeURIComponent(event.target.value)}; path=/; max-age=31536000; samesite=lax`;
              window.location.reload();
            }}
            className="w-full rounded-xl border border-white/15 bg-white/5 px-3 py-2 text-xs font-semibold text-white"
          >
            <option value="en" className="text-navy-950">
              {t("language.english")}
            </option>
          </select>
          <p className="mt-1 text-[10px] leading-snug text-navy-300">{t("language.note")}</p>
        </div>
        <button
          type="button"
          onClick={logout}
          className="flex w-full items-center justify-center gap-2 rounded-xl border border-white/15 bg-white/5 px-3 py-2 text-xs font-semibold text-white transition hover:border-saffron-400/50 hover:bg-white/10"
        >
          <LogOut className="h-3.5 w-3.5 text-saffron-300" aria-hidden="true" />
          {demo ? t("demo.exit") : t("nav.signOut")}
        </button>
      </div>
    </div>
  );

  return (
    <div className="surface-ambient flex min-h-screen flex-col bg-surface lg:flex-row">
      <a
        href="#main-content"
        className="sr-only focus:not-sr-only focus:absolute focus:left-4 focus:top-4 focus:z-50 focus:rounded-lg focus:bg-saffron-400 focus:px-3 focus:py-2 focus:text-sm focus:font-semibold focus:text-navy-950"
      >
        {t("brand.skipToContent")}
      </a>

      <header className="sticky top-0 z-30 flex items-center justify-between border-b border-white/10 bg-navy-950/95 px-4 py-3 text-white backdrop-blur-md lg:hidden">
        <Link href="/" className="flex items-center gap-2.5">
          <BrandMark className="h-8 w-8 shrink-0" />
          <span className="font-bold tracking-tight">{t("brand.name")}</span>
          {demo && (
            <span className="rounded bg-saffron-400 px-1.5 py-0.5 text-[10px] font-extrabold uppercase tracking-widest text-white">
              {t("demo.badge")}
            </span>
          )}
        </Link>
        <button
          type="button"
          onClick={() => setMobileOpen(true)}
          aria-label={t("appShell.openNavigationMenu")}
          aria-expanded={mobileOpen}
          aria-controls="mobile-nav-drawer"
          className="rounded-lg p-1.5 text-navy-100 hover:bg-white/10"
        >
          <Menu className="h-5 w-5" aria-hidden="true" />
        </button>
      </header>

      {mobileOpen && (
        <div
          id="mobile-nav-drawer"
          ref={mobileDrawerRef}
          role="dialog"
          aria-modal="true"
          aria-label={t("appShell.navigationMenu")}
          tabIndex={-1}
          className="fixed inset-0 z-50 flex lg:hidden"
        >
          <div className="h-full w-72 shrink-0 shadow-2xl">{sidebarContent}</div>
          <button
            type="button"
            aria-label={t("appShell.dismissNavigation")}
            className="flex-1 bg-navy-950/60 backdrop-blur-sm"
            onClick={() => setMobileOpen(false)}
          />
        </div>
      )}

      <aside
        className="hidden w-64 shrink-0 lg:sticky lg:top-0 lg:block lg:h-screen"
        aria-label={t("appShell.primaryNavigation")}
      >
        {sidebarContent}
      </aside>

      <div className="flex min-w-0 flex-1 flex-col">
        <DemoBanner />
        <main id="main-content" className="min-w-0 flex-1 px-4 py-6 sm:px-8 sm:py-8">
          <div className="mx-auto max-w-6xl">
            {pathname === "/" && <DemoGuide />}
            {children}
          </div>
        </main>
      </div>
    </div>
  );
}
