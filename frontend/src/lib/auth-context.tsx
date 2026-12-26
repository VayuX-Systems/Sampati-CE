"use client";

import React, { createContext, useContext, useEffect, useState } from "react";
import { usePathname, useRouter } from "next/navigation";
import { api } from "./api-client";
import type { Role, User } from "./openapi.types";

interface AuthContextValue {
  user: User | null;
  loading: boolean;
  hasRole: (min: Role) => boolean;
  refreshUser: () => Promise<void>;
  setSession: (token: string, user: User) => void;
  logout: () => Promise<void>;
}

const ROLE_RANK: Record<Role, number> = { viewer: 1, editor: 2, admin: 3 };
const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: React.ReactNode }) {
  const [user, setUser] = useState<User | null>(null);
  const [loading, setLoading] = useState(true);
  const pathname = usePathname();
  const router = useRouter();

  const refreshUser = async () => {
    try {
      const me = await api.me();
      setUser(me);
    } catch {
      setUser(null);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    refreshUser();
  }, []);

  useEffect(() => {
    if (!loading && !user && pathname !== "/login") {
      router.replace("/login");
    }
  }, [loading, user, pathname, router]);

  const setSession = (token: string, nextUser: User) => {
    if (typeof window !== "undefined") {
      window.localStorage.setItem("sampati_token", token);
    }
    setUser(nextUser);
  };

  const logout = async () => {
    try {
      await api.logout();
    } catch {
      // ignore
    }
    if (typeof window !== "undefined") {
      window.localStorage.removeItem("sampati_token");
    }
    setUser(null);
    router.replace("/login");
  };

  const hasRole = (min: Role) => {
    if (!user) return false;
    return ROLE_RANK[user.role] >= ROLE_RANK[min];
  };

  return (
    <AuthContext.Provider value={{ user, loading, hasRole, refreshUser, setSession, logout }}>
      {children}
    </AuthContext.Provider>
  );
}

export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error("useAuth must be used inside AuthProvider");
  return ctx;
}
