import type {
  AIStatus,
  ApiKeyMetadata,
  AuditEvent,
  AuthStatus,
  Control,
  ControlsSummary,
  Paged,
  DemoSession,
  DemoStatus,
  EvidenceRecord,
  ExplainFindingResponse,
  ExportFormat,
  ExportPreview,
  ExportRecord,
  Finding,
  FindingDetail,
  FirstEvidenceChecklist,
  FrameworkSummary,
  InstalledPluginRecord,
  JobRun,
  LoginResponse,
  ManualEvidence,
  MappingSuggestionResponse,
  MarketplaceFetchResponse,
  OrganizationProfile,
  Overview,
  PackApplicability,
  PluginInstance,
  PluginManifest,
  PostureHistory,
  Role,
  SessionInfo,
  User,
  PublicScope,
  WebhookAttempt,
  WebhookDelivery,
  WebhookEventType,
  WebhookSubscription,
} from "./openapi.types";
import {
  buildExportFallbackFilename,
  resolveDownloadFilename,
  runExportAndDownload,
  type ExportAndDownloadOptions,
  type ExportAndDownloadResult,
} from "./export-utils";
import { demoSessionEnded, isDemoMode, leaveDemo, sessionHeaders } from "./workspace";
import {
  normalizeCommonControlDetail,
  normalizeCommonControlList,
  type CommonControlDetail,
  type CommonControlSummary,
} from "./common-controls";
import {
  normalizeReviewQueueEntry,
  normalizeReviewQueueList,
  type ReviewQueueEntry,
  type ReviewQueueList,
  type ReviewQueueStatus,
  type ReviewResolveAction,
} from "./review-queue";

const API_BASE = (process.env.NEXT_PUBLIC_API_URL ?? "").replace(/\/+$/, "");

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

/** The demo workspace was reset, removed or the session ran out: go back to the real one. */
function dropEndedDemoSession(status: number, primary: boolean): void {
  if (primary || typeof window === "undefined") return;
  if (isDemoMode() && demoSessionEnded(status)) {
    leaveDemo();
    window.location.assign("/");
  }
}

async function request<T>(path: string, init: RequestInit = {}, primary = false): Promise<T> {
  const headers = new Headers(init.headers);
  if (!headers.has("Content-Type") && init.body && !(init.body instanceof FormData)) {
    headers.set("Content-Type", "application/json");
  }
  for (const [name, value] of Object.entries(sessionHeaders(primary))) {
    headers.set(name, value);
  }
  const resp = await fetch(`${API_BASE}${path}`, {
    ...init,
    headers,
    credentials: "include",
    // No forced no-store: the server marks sensitive responses no-store
    // itself, and paginated list GETs are private/no-cache with an ETag,
    // so the browser revalidates instead of re-downloading every page.
    cache: "default",
  });
  if (!resp.ok) {
    dropEndedDemoSession(resp.status, primary);
    let detail = resp.statusText;
    try {
      const data = await resp.json();
      detail = data.detail || detail;
    } catch {
      // ignore non-JSON body
    }
    throw new ApiError(resp.status, String(detail));
  }
  if (resp.status === 204) {
    return undefined as T;
  }
  return resp.json() as Promise<T>;
}

/**
 * GET one page of a server-paginated list. The body stays a plain array;
 * the matching total travels in X-Total-Count. Against an older server
 * without those headers the page itself is the best total available.
 */
async function requestPaged<T>(path: string): Promise<Paged<T>> {
  const headers = new Headers();
  for (const [name, value] of Object.entries(sessionHeaders(false))) {
    headers.set(name, value);
  }
  const resp = await fetch(`${API_BASE}${path}`, {
    headers,
    credentials: "include",
    cache: "default",
  });
  if (!resp.ok) {
    dropEndedDemoSession(resp.status, false);
    let detail = resp.statusText;
    try {
      const data = await resp.json();
      detail = data.detail || detail;
    } catch {
      // ignore non-JSON body
    }
    throw new ApiError(resp.status, String(detail));
  }
  const items = (await resp.json()) as T[];
  const headerInt = (name: string, fallback: number) => {
    const raw = resp.headers.get(name);
    const value = raw === null ? NaN : Number(raw);
    return Number.isFinite(value) ? value : fallback;
  };
  const limit = headerInt("x-limit", items.length);
  const total = headerInt("x-total-count", items.length);
  return {
    items,
    total,
    limit,
    offset: headerInt("x-offset", 0),
    totalPages: headerInt(
      "x-total-pages",
      limit > 0 ? Math.ceil(total / limit) : 0
    ),
  };
}

function withQuery(path: string, params?: URLSearchParams): string {
  const query = params?.toString();
  return query ? `${path}?${query}` : path;
}

export async function downloadWithAuth(path: string, fallbackName: string): Promise<string> {
  const resp = await fetch(`${API_BASE}${path}`, {
    credentials: "include",
    headers: sessionHeaders(),
  });
  if (!resp.ok) {
    dropEndedDemoSession(resp.status, false);
    let detail = `Download failed (${resp.status})`;
    try {
      const data = await resp.json();
      if (data?.detail) detail = String(data.detail);
    } catch {
      // ignore non-JSON error body
    }
    throw new ApiError(resp.status, detail);
  }
  const filename = resolveDownloadFilename(
    resp.headers.get("content-disposition"),
    fallbackName,
    isDemoMode()
  );
  const blob = await resp.blob();
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
  return filename;
}

export function exportAndDownload(
  options: ExportAndDownloadOptions
): Promise<ExportAndDownloadResult> {
  return runExportAndDownload(options, {
    createExport: api.createExport,
    download: downloadWithAuth,
  });
}

export function downloadExportRecord(exp: ExportRecord): Promise<string> {
  return downloadWithAuth(`/v1/exports/${exp.id}/download`, buildExportFallbackFilename(exp));
}

export const api = {
  baseUrl: API_BASE,
  listApiKeys: () => request<ApiKeyMetadata[]>("/v1/api-keys"),
  createApiKey: (name: string, scopes: PublicScope[], expires_at?: string) =>
    request<ApiKeyMetadata & { key: string }>("/v1/api-keys", {
      method: "POST", body: JSON.stringify({ name, scopes, expires_at: expires_at || null }),
    }),
  revokeApiKey: (id: string) => request<void>(`/v1/api-keys/${encodeURIComponent(id)}`, { method: "DELETE" }),
  listWebhooks: () => request<WebhookSubscription[]>("/v1/webhooks"),
  createWebhook: (destination_url: string, events: WebhookEventType[]) =>
    request<WebhookSubscription & { signing_secret: string }>("/v1/webhooks", {
      method: "POST", body: JSON.stringify({ destination_url, events }),
    }),
  disableWebhook: (id: string) => request<void>(`/v1/webhooks/${encodeURIComponent(id)}`, { method: "DELETE" }),
  webhookDeliveries: (id: string) => request<WebhookDelivery[]>(`/v1/webhooks/${encodeURIComponent(id)}/deliveries`),
  webhookAttempts: (id: string) => request<WebhookAttempt[]>(`/v1/webhook-deliveries/${encodeURIComponent(id)}/attempts`),
  authStatus: () => request<AuthStatus>("/v1/auth/status"),
  bootstrap: (
    body: {
      org_name: string;
      entity_name: string;
      industry: string;
      country: string;
      admin_email: string;
      admin_name: string;
      focus_framework?: string;
      admin_password: string;
    },
    bootstrapToken?: string
  ) =>
    request<LoginResponse>("/v1/auth/bootstrap", {
      method: "POST",
      headers: bootstrapToken?.trim()
        ? { "X-Bootstrap-Token": bootstrapToken.trim() }
        : undefined,
      body: JSON.stringify(body),
    }),
  login: (email: string, password: string) =>
    request<LoginResponse>("/v1/auth/login", { method: "POST", body: JSON.stringify({ email, password }) }),
  logout: () => request<{ ok: boolean }>("/v1/auth/logout", { method: "POST" }),
  changePassword: (current_password: string, new_password: string) =>
    request<LoginResponse>("/v1/auth/change-password", {
      method: "POST",
      body: JSON.stringify({ current_password, new_password }),
    }),
  me: () => request<User>("/v1/auth/me"),
  listSessions: () =>
    request<{ sessions: SessionInfo[] }>("/v1/auth/sessions").then((r) => r.sessions),
  revokeSession: (id: string) =>
    request<{ ok: boolean }>(`/v1/auth/sessions/${encodeURIComponent(id)}`, {
      method: "DELETE",
    }),
  revokeAllSessions: () =>
    request<{ ok: boolean }>("/v1/auth/sessions/revoke-all", { method: "POST" }),
  organizationProfile: () => request<OrganizationProfile>("/v1/organization"),
  updateOrganizationProfile: (body: OrganizationProfile) =>
    request<OrganizationProfile>("/v1/organization", {
      method: "PUT",
      body: JSON.stringify(body),
    }),
  // Demo management always talks to the real workspace, with the real session if there is one.
  demoStatus: () => request<DemoStatus>("/v1/demo", {}, true),
  demoStart: (bootstrapToken?: string) =>
    request<DemoSession>(
      "/v1/demo/start",
      {
        method: "POST",
        headers: bootstrapToken?.trim()
          ? { "X-Bootstrap-Token": bootstrapToken.trim() }
          : undefined,
      },
      true
    ),
  demoReset: (bootstrapToken?: string) =>
    request<DemoSession>(
      "/v1/demo/reset",
      {
        method: "POST",
        headers: bootstrapToken?.trim()
          ? { "X-Bootstrap-Token": bootstrapToken.trim() }
          : undefined,
      },
      true
    ),
  demoRemove: (bootstrapToken?: string) =>
    request<{ removed: boolean }>(
      "/v1/demo",
      {
        method: "DELETE",
        headers: bootstrapToken?.trim()
          ? { "X-Bootstrap-Token": bootstrapToken.trim() }
          : undefined,
      },
      true
    ),
  listUsers: () => request<User[]>("/v1/users"),
  createUser: (body: { email: string; full_name: string; password: string; role: Role }) =>
    request<User>("/v1/users", { method: "POST", body: JSON.stringify(body) }),
  updateUser: (
    id: string,
    body: { role?: Role; is_active?: boolean; full_name?: string; new_password?: string }
  ) => request<User>(`/v1/users/${id}`, { method: "PATCH", body: JSON.stringify(body) }),
  setFocusFramework: (framework: string | null) =>
    request<{ focus_framework: string | null }>("/v1/overview/focus-framework", {
      method: "PUT",
      body: JSON.stringify({ framework }),
    }),
  overview: () => request<Overview>("/v1/overview"),
  listFrameworks: () => request<FrameworkSummary[]>("/v1/frameworks"),
  postureHistory: (range: { from: string; to: string }) =>
    request<PostureHistory>(
      `/v1/posture/history?from=${encodeURIComponent(range.from)}&to=${encodeURIComponent(range.to)}`
    ),
  applicabilityPacks: () => request<{ packs: PackApplicability[] }>("/v1/applicability/packs"),
  listControls: (params?: URLSearchParams) =>
    requestPaged<Control>(withQuery("/v1/controls", params)),
  controlsSummary: (params?: URLSearchParams) =>
    request<ControlsSummary>(withQuery("/v1/controls/summary", params)),
  firstEvidenceChecklist: (framework?: string) =>
    request<FirstEvidenceChecklist>(
      `/v1/setup/first-evidence${framework ? `?framework=${encodeURIComponent(framework)}` : ""}`
    ),
  collectLocalSystem: () =>
    request<{
      collector: string;
      scope: string;
      records: Array<{ evidence_type: string; resource_id: string }>;
      evaluation: { evaluated_controls: number; pass: number; fail: number; partial: number; unknown: number };
      note: string;
    }>("/v1/setup/local-collector/collect", { method: "POST" }),
  // Common control layer. Same /v1 convention as every other route here;
  // responses are normalized so alternate envelope/field spellings and a
  // not-yet-deployed backend (404) degrade gracefully in the UI.
  listCommonControls: async (): Promise<CommonControlSummary[]> =>
    normalizeCommonControlList(await request<unknown>("/v1/common-controls")),
  /** Raw list payload, for row-level mapping data when the API includes it. */
  listCommonControlsRaw: () => request<unknown>("/v1/common-controls"),
  getCommonControl: async (id: string): Promise<CommonControlDetail | null> =>
    normalizeCommonControlDetail(
      await request<unknown>(`/v1/common-controls/${encodeURIComponent(id)}`),
      id
    ),
  // Auto-mapping review queue: uncertain plugin-control matches waiting for
  // a human. Resolving is admin-only on the server; the UI also hides the
  // actions from non-admins instead of letting them fail.
  listReviewQueue: async (status?: ReviewQueueStatus): Promise<ReviewQueueList> =>
    normalizeReviewQueueList(
      await request<unknown>(
        `/v1/common-controls/review-queue${status ? `?status=${encodeURIComponent(status)}` : ""}`
      )
    ),
  resolveReviewQueueEntry: async (
    id: string,
    action: ReviewResolveAction,
    commonControlId?: string
  ): Promise<ReviewQueueEntry | null> =>
    normalizeReviewQueueEntry(
      await request<unknown>(
        `/v1/common-controls/review-queue/${encodeURIComponent(id)}/resolve`,
        {
          method: "POST",
          body: JSON.stringify({
            action,
            ...(commonControlId ? { common_control_id: commonControlId } : {}),
          }),
        }
      )
    ),
  pluginCatalog: () =>
    request<{
      plugins: PluginManifest[];
      load_errors: Array<Record<string, string>>;
      installed?: InstalledPluginRecord[];
    }>("/v1/plugins/catalog"),
  installPluginArchive: (file: File) => {
    const fd = new FormData();
    fd.append("file", file);
    return request<{ installed: InstalledPluginRecord }>("/v1/plugins/install", {
      method: "POST",
      body: fd,
    });
  },
  installYamlCompliancePack: (body: {
    manifest_yaml: string;
    controls_yaml: string;
    laws?: Array<{ filename: string; content: string }>;
  }) =>
    request<{ installed: InstalledPluginRecord }>("/v1/plugins/install-yaml", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  toggleInstalledPlugin: (pluginId: string, enabled: boolean) =>
    request<{
      plugin_id: string;
      enabled: boolean;
      synced_controls: number;
      pruned_controls: number;
    }>(`/v1/plugins/catalog/${encodeURIComponent(pluginId)}`, {
      method: "PATCH",
      body: JSON.stringify({ enabled }),
    }),
  uninstallPlugin: (pluginId: string) =>
    request<{ uninstalled: string; pruned_controls: number; pruned_chunks: number }>(
      `/v1/plugins/catalog/${encodeURIComponent(pluginId)}`,
      { method: "DELETE" }
    ),
  marketplaceIndex: () => request<MarketplaceFetchResponse>("/v1/marketplace"),
  installMarketplacePlugin: (plugin_id: string, version?: string, allow_unverified = false) =>
    request<{ installed: InstalledPluginRecord }>("/v1/marketplace/install", {
      method: "POST",
      body: JSON.stringify({ plugin_id, version, allow_unverified }),
    }),
  syncPlugins: () =>
    request<{
      synced_controls: number;
      pruned_controls: number;
      pruned_chunks: number;
      platform_plugins: string[];
      compliance_plugins: string[];
      load_errors: Array<Record<string, string>>;
    }>("/v1/plugins/sync", { method: "POST" }),
  pluginInstances: () => request<PluginInstance[]>("/v1/plugins/instances"),
  createPluginInstance: (body: {
    plugin_id: string;
    display_name: string;
    config: Record<string, unknown>;
    secrets: Record<string, string>;
  }) => request<PluginInstance>("/v1/plugins/instances", { method: "POST", body: JSON.stringify(body) }),
  updatePluginInstance: (
    id: string,
    body: {
      display_name?: string;
      config?: Record<string, unknown>;
      schedule_cron?: string | null;
      enabled?: boolean;
    }
  ) => request<PluginInstance>(`/v1/plugins/instances/${id}`, { method: "PATCH", body: JSON.stringify(body) }),
  deletePluginInstance: (id: string) => request<void>(`/v1/plugins/instances/${id}`, { method: "DELETE" }),
  testPluginInstance: (id: string) =>
    request<{ ok: boolean; message: string; details: Record<string, unknown> }>(
      `/v1/plugins/instances/${id}/test`,
      { method: "POST" }
    ),
  collectPluginInstance: (id: string, mode: "auto" | "sync" | "queue" = "sync") =>
    request<{ job_run_id: string; status: string; mode: string; summary: Record<string, unknown> }>(
      `/v1/plugins/instances/${id}/collect?mode=${mode}`,
      { method: "POST" }
    ),
  rotatePluginSecret: (id: string, field_name: string, new_value: string) =>
    request<PluginInstance>(`/v1/plugins/instances/${id}/rotate-secret`, {
      method: "POST",
      body: JSON.stringify({ field_name, new_value }),
    }),
  listEvidence: (params?: URLSearchParams) =>
    requestPaged<EvidenceRecord>(withQuery("/v1/evidence", params)),
  listManualEvidence: (params?: URLSearchParams) =>
    requestPaged<ManualEvidence>(withQuery("/v1/evidence/manual", params)),
  createManualEvidence: (body: {
    control_id: string;
    framework?: string;
    title: string;
    document_ref: string;
    file_type: string;
    summary: string;
    attestation: string;
    expires_at: string;
  }) => request<ManualEvidence>("/v1/evidence/manual", { method: "POST", body: JSON.stringify(body) }),
  uploadManualEvidence: (formData: FormData) =>
    request<ManualEvidence>("/v1/evidence/manual/upload", { method: "POST", body: formData }),
  listFindings: (params?: URLSearchParams) =>
    requestPaged<Finding>(withQuery("/v1/findings", params)),
  getFinding: (id: string) => request<FindingDetail>(`/v1/findings/${id}`),
  updateFinding: (id: string, body: { owner_user_id?: string | null; triage_note?: string }) =>
    request<Finding>(`/v1/findings/${id}`, { method: "PATCH", body: JSON.stringify(body) }),
  recheckFinding: (id: string) => request<FindingDetail>(`/v1/findings/${id}/recheck`, { method: "POST" }),
  evaluateAll: () =>
    request<{ evaluated_controls: number; counts: Record<string, number> }>("/v1/findings/evaluate", {
      method: "POST",
    }),
  listExports: () => request<ExportRecord[]>("/v1/exports"),
  previewExport: (framework?: string, status?: string) =>
    request<ExportPreview>("/v1/exports/preview", {
      method: "POST",
      body: JSON.stringify({
        framework: framework || null,
        status: status || null,
      }),
    }),
  deleteExport: (id: string) =>
    request<void>(`/v1/exports/${encodeURIComponent(id)}`, { method: "DELETE" }),
  createExport: (format: ExportFormat, framework?: string, status?: string) =>
    request<ExportRecord>("/v1/exports", {
      method: "POST",
      body: JSON.stringify({
        format,
        framework: framework || null,
        status: status || null,
      }),
    }),
  downloadExportUrl: (id: string) => `${API_BASE}/v1/exports/${id}/download`,
  listJobs: () => request<JobRun[]>("/v1/jobs"),
  listAuditEvents: (action?: string) =>
    request<AuditEvent[]>(`/v1/audit-events${action ? `?action=${encodeURIComponent(action)}` : ""}`),
  aiStatus: () => request<AIStatus>("/v1/ai/status"),
  updateAiConfig: (body: {
    provider: "none" | "openai" | "anthropic" | "ollama";
    model: string;
    base_url: string;
    api_key?: string;
    enabled: boolean;
  }) => request<AIStatus>("/v1/ai/config", { method: "PUT", body: JSON.stringify(body) }),
  explainFinding: (id: string) =>
    request<ExplainFindingResponse>(`/v1/ai/explain-finding/${id}`, { method: "POST" }),
  suggestMappings: (policy_text: string, framework?: string) =>
    request<MappingSuggestionResponse>("/v1/ai/suggest-mappings", {
      method: "POST",
      body: JSON.stringify({ policy_text, framework: framework || null }),
    }),
  redactPreview: (text: string) =>
    request<{ redacted_text: string; counts: Record<string, number> }>("/v1/ai/redact-preview", {
      method: "POST",
      body: JSON.stringify({ text }),
    }),
};
