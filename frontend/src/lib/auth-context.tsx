"use client";

import React, { createContext, useContext, useEffect, useState } from "react";
import { usePathname, useRouter } from "next/navigation";
import { api } from "./api-client";
import type { Role, User } from "./openapi.types";
import {
  loginUrlFor,
  minutesUntilExpiry,
  rememberReturnTo,
  sessionState,
} from "./session";
import {
  clearLegacyTokenStorage,
  enterDemo as markDemoWorkspace,
  isDemoMode,
  leaveDemo,
} from "./workspace";

interface AuthContextValue {
  user: User | null;
  loading: boolean;
  hasRole: (min: Role) => boolean;
  refreshUser: () => Promise<void>;
  setSession: (user: User, sessionExpiresAt?: string) => void;
  logout: () => Promise<void>;
  /** When the current session ends, if the server reported it. */
  sessionExpiresAt: string | null;
  /** Minutes left once the session is inside the warning window. */
  sessionWarningMinutes: number | null;
  /** Sign out and back in without losing the current page. */
  signInAgain: () => Promise<void>;
  /** True while the browser is looking at the demo workspace. */
  demo: boolean;
  /** Whether this instance offers a demo workspace at all. */
  demoAvailable: boolean;
  enterDemo: (bootstrapToken?: string) => Promise<void>;
  resetDemo: (bootstrapToken?: string) => Promise<void>;
  removeDemo: (bootstrapToken?: string) => Promise<void>;
  exitDemo: () => void;
}

const ROLE_RANK: Record<Role, number> = { viewer: 1, editor: 2, admin: 3 };
const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: React.ReactNode }) {
  const [user, setUser] = useState<User | null>(null);
  const [sessionExpiresAt, setSessionExpiresAt] = useState<string | null>(null);
  const [sessionWarningMinutes, setSessionWarningMinutes] = useState<number | null>(null);
  const [loading, setLoading] = useState(true);
  const [demo, setDemo] = useState(false);
  const [demoAvailable, setDemoAvailable] = useState(false);
  const pathname = usePathname();
  const router = useRouter();

  const refreshUser = async () => {
    try {
      const me = await api.me();
      setUser(me);
      setSessionExpiresAt(me.session_expires_at ?? null);
    } catch {
      setUser(null);
      setSessionExpiresAt(null);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    clearLegacyTokenStorage();
    setDemo(isDemoMode());
    refreshUser();
    api
      .authStatus()
      .then((s) => setDemoAvailable(Boolean(s.demo_available) || s.workspace === "demo"))
      .catch(() => setDemoAvailable(false));
  }, []);

  useEffect(() => {
    if (!loading && !user && pathname !== "/login") {
      // Preserve the page the user was on so sign-in returns them
      // there instead of dropping them on the dashboard (#141).
      const current =
        typeof window !== "undefined"
          ? `${window.location.pathname}${window.location.search}`
          : pathname;
      rememberReturnTo(current);
      router.replace(loginUrlFor(current));
    }
  }, [loading, user, pathname, router]);

  // Warn before the session ends, and when it does end, keep the
  // current page for the sign-in round trip (#141). The demo
  // workspace has its own ended-session handling in the API client.
  useEffect(() => {
    if (!user || !sessionExpiresAt || isDemoMode()) {
      setSessionWarningMinutes(null);
      return;
    }
    const check = () => {
      const state = sessionState(sessionExpiresAt);
      if (state === "expired") {
        const current = `${window.location.pathname}${window.location.search}`;
        rememberReturnTo(current);
        setUser(null);
        setSessionExpiresAt(null);
        setSessionWarningMinutes(null);
        router.replace(loginUrlFor(current));
      } else if (state === "expiring") {
        setSessionWarningMinutes(minutesUntilExpiry(sessionExpiresAt));
      } else {
        setSessionWarningMinutes(null);
      }
    };
    check();
    const timer = window.setInterval(check, 15000);
    return () => window.clearInterval(timer);
  }, [user, sessionExpiresAt, router]);

  const setSession = (nextUser: User, expiresAt?: string) => {
    // The session is the HttpOnly cookie the backend set; the page
    // never holds a token copy.
    clearLegacyTokenStorage();
    setUser(nextUser);
    setSessionExpiresAt(expiresAt ?? nextUser.session_expires_at ?? null);
    setSessionWarningMinutes(null);
  };

  // A full page load, so no screen keeps data from the other workspace in memory.
  const reloadTo = (path: string) => {
    if (typeof window !== "undefined") window.location.assign(path);
  };

  const enterDemo = async (bootstrapToken?: string) => {
    // The demo session cookie is set by the response; only the
    // workspace flag is kept locally.
    await api.demoStart(bootstrapToken);
    markDemoWorkspace();
    reloadTo("/");
  };

  const resetDemo = async (bootstrapToken?: string) => {
    await api.demoReset(bootstrapToken);
    markDemoWorkspace();
    reloadTo("/");
  };

  const exitDemo = () => {
    leaveDemo();
    reloadTo("/");
  };

  const removeDemo = async (bootstrapToken?: string) => {
    await api.demoRemove(bootstrapToken);
    exitDemo();
  };

  const logout = async () => {
    if (isDemoMode()) {
      // "Sign out" inside the demo leaves the demo; the real session is not touched.
      exitDemo();
      return;
    }
    try {
      await api.logout();
    } catch {
      // ignore
    }
    clearLegacyTokenStorage();
    setUser(null);
    setSessionExpiresAt(null);
    setSessionWarningMinutes(null);
    router.replace("/login");
  };

  // From the expiry warning: end this session and sign in again,
  // returning to the page the user is looking at.
  const signInAgain = async () => {
    const current =
      typeof window !== "undefined"
        ? `${window.location.pathname}${window.location.search}`
        : "/";
    rememberReturnTo(current);
    try {
      await api.logout();
    } catch {
      // The session may already be gone; sign-in is still the next step.
    }
    clearLegacyTokenStorage();
    setUser(null);
    setSessionExpiresAt(null);
    setSessionWarningMinutes(null);
    router.replace(loginUrlFor(current));
  };

  const hasRole = (min: Role) => {
    if (!user) return false;
    return ROLE_RANK[user.role] >= ROLE_RANK[min];
  };

  return (
    <AuthContext.Provider
      value={{
        user,
        loading,
        hasRole,
        refreshUser,
        setSession,
        logout,
        sessionExpiresAt,
        sessionWarningMinutes,
        signInAgain,
        demo,
        demoAvailable,
        enterDemo,
        resetDemo,
        removeDemo,
        exitDemo,
      }}
    >
      {children}
    </AuthContext.Provider>
  );
}

export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error("useAuth must be used inside AuthProvider");
  return ctx;
}
