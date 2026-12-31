// Which workspace the browser is talking to. Both session tokens
// live in HttpOnly cookies the page cannot read (the primary session
// cookie and a separate demo session cookie), so nothing secret is
// kept in browser storage. The only thing stored here is the
// workspace flag, in sessionStorage so closing the tab leaves the
// demo, and every demo request carries the X-Sampati-Workspace
// header that tells the server to answer from the demo workspace.

export const WORKSPACE_HEADER = "X-Sampati-Workspace";
export const WORKSPACE_KEY = "sampati_workspace";
export const DEMO_GUIDE_KEY = "sampati_demo_guide_dismissed";

/** Storage keys older builds kept session tokens in. Removed on sight. */
const LEGACY_TOKEN_KEYS = ["sampati_token", "sampati_demo_token"];

export type KeyValueStore = Pick<Storage, "getItem" | "setItem" | "removeItem">;

function browserStore(): KeyValueStore | null {
  return typeof window !== "undefined" ? window.sessionStorage : null;
}

/**
 * Delete session tokens older builds left in localStorage. The
 * cookies are the session now; a stored copy only helps an attacker
 * who finds a script-injection hole.
 */
export function clearLegacyTokenStorage(): void {
  if (typeof window === "undefined") return;
  try {
    for (const key of LEGACY_TOKEN_KEYS) {
      window.localStorage.removeItem(key);
      window.sessionStorage.removeItem(key);
    }
    // The workspace flag used to live in localStorage too.
    window.localStorage.removeItem(WORKSPACE_KEY);
  } catch {
    // Storage can be unavailable (private mode); cookies still work.
  }
}

export function isDemoMode(store: KeyValueStore | null = browserStore()): boolean {
  if (!store) return false;
  return store.getItem(WORKSPACE_KEY) === "demo";
}

/** Switch to the demo workspace. The demo session cookie is already set. */
export function enterDemo(store: KeyValueStore | null = browserStore()): void {
  clearLegacyTokenStorage();
  if (!store) return;
  store.setItem(WORKSPACE_KEY, "demo");
  store.removeItem(DEMO_GUIDE_KEY);
}

/** Back to the real workspace. Only demo state is cleared. */
export function leaveDemo(store: KeyValueStore | null = browserStore()): void {
  clearLegacyTokenStorage();
  if (!store) return;
  store.removeItem(WORKSPACE_KEY);
  store.removeItem(DEMO_GUIDE_KEY);
}

/**
 * Headers that select the workspace for a request. Authentication
 * rides the HttpOnly cookies (fetch sends them with
 * `credentials: "include"`), so no Authorization header is built
 * here. `primary` forces the real workspace even while the demo is
 * open, which the demo management calls need.
 */
export function sessionHeaders(
  primary = false,
  store: KeyValueStore | null = browserStore()
): Record<string, string> {
  if (!primary && isDemoMode(store)) {
    return { [WORKSPACE_HEADER]: "demo" };
  }
  return {};
}

/** A file saved from the demo workspace says so in its name. */
export function labelledFileName(name: string, demo: boolean): string {
  if (!demo) return name;
  return name.startsWith("sampati-") ? name.replace("sampati-", "sampati-DEMO-") : `DEMO-${name}`;
}

/** The demo session is over when the workspace was reset, removed or the token expired. */
export function demoSessionEnded(status: number): boolean {
  return status === 401 || status === 410;
}
