"use client";

import React, { useState } from "react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import {
  BookOpenCheck,
  Download,
  FileCheck2,
  LayoutDashboard,
  LogOut,
  Menu,
  PlugZap,
  Settings,
  ShieldAlert,
  ShieldCheck,
  X,
} from "lucide-react";
import { t } from "@/i18n";
import { useAuth } from "@/lib/auth-context";

const NAV_ITEMS = [
  { href: "/", labelKey: "nav.overview", icon: LayoutDashboard },
  { href: "/findings", labelKey: "nav.findings", icon: ShieldAlert },
  { href: "/controls", labelKey: "nav.controls", icon: BookOpenCheck },
  { href: "/plugins", labelKey: "nav.plugins", icon: PlugZap },
  { href: "/evidence", labelKey: "nav.evidence", icon: FileCheck2 },
  { href: "/exports", labelKey: "nav.exports", icon: Download },
  { href: "/settings", labelKey: "nav.settings", icon: Settings },
];

export function AppShell({ children }: { children: React.ReactNode }) {
  const pathname = usePathname();
  const { user, loading, logout } = useAuth();
  const [mobileOpen, setMobileOpen] = useState(false);

  if (loading) {
    return (
      <div className="flex min-h-screen items-center justify-center bg-[#f6f8fb] text-navy-600">
        <div className="text-sm font-medium">Loading Sampati...</div>
      </div>
    );
  }

  if (!user) {
    return null;
  }

  const sidebarContent = (
    <>
      <div className="border-b border-navy-500/60 px-5 py-5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 items-center justify-center rounded-lg bg-saffron-400 text-navy-900">
              <ShieldCheck className="h-5 w-5" aria-hidden="true" />
            </div>
            <div>
              <div className="text-lg font-bold leading-none tracking-tight">{t("brand.name")}</div>
              <div className="mt-1 text-[11px] font-medium uppercase tracking-wider text-navy-200">
                {t("brand.edition")}
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={() => setMobileOpen(false)}
            aria-label="Close navigation menu"
            className="rounded p-1 text-navy-200 hover:bg-navy-700 lg:hidden"
          >
            <X className="h-5 w-5" />
          </button>
        </div>
        <div className="mt-3 h-0.5 w-10 rounded-full bg-saffron-400" aria-hidden="true" />
      </div>

      <nav className="flex-1 space-y-1 px-3 py-4">
        {NAV_ITEMS.map(({ href, labelKey, icon: Icon }) => {
          const active = href === "/" ? pathname === "/" : pathname.startsWith(href);
          return (
            <Link
              key={href}
              href={href}
              onClick={() => setMobileOpen(false)}
              aria-current={active ? "page" : undefined}
              className={`flex items-center gap-3 rounded-lg px-3 py-2.5 text-sm font-medium transition-colors ${
                active
                  ? "bg-navy-800 text-white shadow-sm ring-1 ring-saffron-400/60"
                  : "text-navy-100 hover:bg-navy-700 hover:text-white"
              }`}
            >
              <Icon
                className={`h-4 w-4 ${active ? "text-saffron-400" : "text-navy-200"}`}
                aria-hidden="true"
              />
              <span>{t(labelKey)}</span>
            </Link>
          );
        })}
      </nav>

      <div className="border-t border-navy-500/60 px-4 py-4">
        <div className="mb-3 truncate">
          <div className="truncate text-sm font-semibold text-white">{user.full_name}</div>
          <div className="flex items-center gap-2 text-xs text-navy-200">
            <span className="truncate">{user.email}</span>
            <span className="rounded bg-navy-800 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-saffron-300">
              {user.role}
            </span>
          </div>
        </div>
        <button
          type="button"
          onClick={logout}
          className="flex w-full items-center justify-center gap-2 rounded-lg border border-navy-400/50 bg-navy-700 px-3 py-2 text-xs font-semibold text-white transition hover:bg-navy-800"
        >
          <LogOut className="h-3.5 w-3.5" aria-hidden="true" />
          {t("nav.signOut")}
        </button>
      </div>
    </>
  );

  return (
    <div className="flex min-h-screen flex-col bg-[#f6f8fb] lg:flex-row">
      <a
        href="#main-content"
        className="sr-only focus:not-sr-only focus:absolute focus:left-4 focus:top-4 focus:z-50 focus:rounded focus:bg-saffron-400 focus:px-3 focus:py-2 focus:text-sm focus:font-semibold focus:text-navy-900"
      >
        {t("brand.skipToContent")}
      </a>

      <header className="flex items-center justify-between bg-navy-600 px-4 py-3 text-white lg:hidden">
        <div className="flex items-center gap-2">
          <ShieldCheck className="h-5 w-5 text-saffron-400" aria-hidden="true" />
          <span className="font-bold">{t("brand.name")}</span>
        </div>
        <button
          type="button"
          onClick={() => setMobileOpen(true)}
          aria-label="Open navigation menu"
          className="rounded p-1 hover:bg-navy-700"
        >
          <Menu className="h-5 w-5" />
        </button>
      </header>

      {mobileOpen && (
        <div className="fixed inset-0 z-50 flex lg:hidden">
          <div className="flex w-64 flex-col bg-navy-600 text-white shadow-2xl">{sidebarContent}</div>
          <button
            type="button"
            aria-label="Dismiss navigation"
            className="flex-1 bg-navy-900/50"
            onClick={() => setMobileOpen(false)}
          />
        </div>
      )}

      <aside
        className="hidden w-64 shrink-0 flex-col bg-navy-600 text-white lg:flex"
        aria-label="Primary navigation"
      >
        {sidebarContent}
      </aside>

      <main id="main-content" className="min-w-0 flex-1 px-4 py-6 sm:px-8 sm:py-7">
        <div className="mx-auto max-w-6xl">{children}</div>
      </main>
    </div>
  );
}
