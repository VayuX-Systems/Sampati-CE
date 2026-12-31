import { NextResponse, type NextRequest } from "next/server";

// Per-request browser security headers for dashboard pages.
//
// Content-Security-Policy: scripts need the per-request nonce, so
// inline script injection has nothing to ride on ('unsafe-inline'
// is gone). Next.js stamps its own bootstrap scripts with the nonce
// found in the request CSP header, and the root layout stamps the
// theme-init script from x-nonce. Styles still allow inline style
// attributes, which React style props produce; style elements stay
// same-origin only.
//
// Strict-Transport-Security is sent only when the request arrived
// over HTTPS (a TLS reverse proxy sets X-Forwarded-Proto), or when
// the operator forces it with SAMPATI_ENABLE_HSTS=1, so a plain
// HTTP local install is never locked into HTTPS it cannot serve.
export function middleware(req: NextRequest) {
  const nonce = Buffer.from(crypto.randomUUID()).toString("base64");
  const isDev = process.env.NODE_ENV === "development";

  const connectOrigins = ["'self'", "http://127.0.0.1:*", "http://localhost:*"];
  const apiBase = process.env.NEXT_PUBLIC_API_BASE_URL || process.env.NEXT_PUBLIC_API_URL;
  if (apiBase) {
    try {
      connectOrigins.push(new URL(apiBase).origin);
    } catch {
      // Ignore a malformed build-time URL; same-origin still works.
    }
  }

  const csp = [
    "default-src 'self'",
    `script-src 'self' 'nonce-${nonce}' 'strict-dynamic'${isDev ? " 'unsafe-eval'" : ""}`,
    "style-src 'self'",
    "style-src-attr 'unsafe-inline'",
    "img-src 'self' data: https:",
    "font-src 'self' data:",
    `connect-src ${connectOrigins.join(" ")}`,
    "frame-ancestors 'none'",
    "base-uri 'self'",
    "form-action 'self'",
    "object-src 'none'",
  ].join("; ");

  const requestHeaders = new Headers(req.headers);
  requestHeaders.set("x-nonce", nonce);
  requestHeaders.set("content-security-policy", csp);

  const response = NextResponse.next({ request: { headers: requestHeaders } });
  response.headers.set("content-security-policy", csp);

  const forwardedProto = req.headers
    .get("x-forwarded-proto")
    ?.split(",")[0]
    ?.trim()
    .toLowerCase();
  if (forwardedProto === "https" || process.env.SAMPATI_ENABLE_HSTS === "1") {
    response.headers.set(
      "strict-transport-security",
      "max-age=31536000; includeSubDomains"
    );
  }
  return response;
}

export const config = {
  // Dashboard pages only: API proxy responses carry the backend's
  // own headers, and static assets need no nonce.
  matcher: ["/((?!v1/|_next/static|_next/image|favicon.ico).*)"],
};
