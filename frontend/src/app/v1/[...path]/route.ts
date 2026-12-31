import type { NextRequest } from "next/server";

export const dynamic = "force-dynamic";
export const runtime = "nodejs";

const HOP_BY_HOP_REQUEST = new Set([
  "host",
  "connection",
  "keep-alive",
  "proxy-authenticate",
  "proxy-authorization",
  "te",
  "trailers",
  "transfer-encoding",
  "upgrade",
  "content-length",
  "expect",
]);

const HOP_BY_HOP_RESPONSE = new Set([
  "connection",
  "keep-alive",
  "proxy-authenticate",
  "proxy-authorization",
  "te",
  "trailers",
  "transfer-encoding",
  "upgrade",
  "content-encoding",
  "set-cookie",
]);

function upstreamBase(): string {
  const raw =
    process.env.SAMPATI_INTERNAL_API_URL ||
    process.env.NEXT_PUBLIC_API_URL ||
    "http://127.0.0.1:8000";
  return raw.replace(/\/+$/, "");
}

async function proxy(
  req: NextRequest,
  context: { params: Promise<{ path: string[] }> }
): Promise<Response> {
  const { path } = await context.params;
  const targetUrl = `${upstreamBase()}/v1/${path.join("/")}${req.nextUrl.search}`;

  const reqHeaders = new Headers();
  req.headers.forEach((value, key) => {
    if (!HOP_BY_HOP_REQUEST.has(key.toLowerCase())) {
      reqHeaders.set(key, value);
    }
  });
  // Forwarded-client headers the backend uses for login throttling
  // and same-host CSRF/CORS checks. X-Forwarded-Host is overwritten
  // from the Host header the browser (or the TLS reverse proxy in
  // front of this dashboard) actually used, so a client cannot
  // spoof it; any client-supplied proxy secret is stripped and
  // replaced with the configured one, which is how the backend
  // knows these headers came from this proxy. X-Forwarded-For is
  // passed through: a TLS proxy in front appends the real client
  // address, and the backend walks the chain past trusted hops.
  const host = req.headers.get("host");
  if (host) {
    reqHeaders.set("x-forwarded-host", host);
  } else {
    reqHeaders.delete("x-forwarded-host");
  }
  if (!reqHeaders.has("x-forwarded-proto")) {
    reqHeaders.set("x-forwarded-proto", req.nextUrl.protocol.replace(":", ""));
  }
  reqHeaders.delete("x-sampati-proxy-secret");
  const proxySecret = process.env.SAMPATI_PROXY_SECRET;
  if (proxySecret) {
    reqHeaders.set("x-sampati-proxy-secret", proxySecret);
  }
  // Request uncompressed bodies so response headers/byte-lengths stay exact.
  reqHeaders.set("accept-encoding", "identity");

  const hasBody = !["GET", "HEAD", "OPTIONS"].includes(req.method.toUpperCase());
  const body = hasBody ? await req.arrayBuffer() : undefined;

  let upstreamResp: Response;
  try {
    upstreamResp = await fetch(targetUrl, {
      method: req.method,
      headers: reqHeaders,
      body,
      redirect: "manual",
    });
  } catch (err) {
    const message = err instanceof Error ? err.message : "Backend API unreachable";
    return Response.json(
      { detail: `Core engine connection failed: ${message}` },
      { status: 502 }
    );
  }

  const outHeaders = new Headers();
  upstreamResp.headers.forEach((value, key) => {
    if (!HOP_BY_HOP_RESPONSE.has(key.toLowerCase())) {
      outHeaders.set(key, value);
    }
  });

  if (typeof upstreamResp.headers.getSetCookie === "function") {
    for (const cookie of upstreamResp.headers.getSetCookie()) {
      outHeaders.append("set-cookie", cookie);
    }
  } else {
    const setCookie = upstreamResp.headers.get("set-cookie");
    if (setCookie) outHeaders.append("set-cookie", setCookie);
  }

  return new Response(upstreamResp.body, {
    status: upstreamResp.status,
    statusText: upstreamResp.statusText,
    headers: outHeaders,
  });
}

export const GET = proxy;
export const POST = proxy;
export const PUT = proxy;
export const PATCH = proxy;
export const DELETE = proxy;
export const OPTIONS = proxy;
export const HEAD = proxy;
