import type {
  AIStatus,
  AuditEvent,
  AuthStatus,
  Control,
  EvidenceRecord,
  ExplainFindingResponse,
  ExportRecord,
  Finding,
  FindingDetail,
  InstalledPluginRecord,
  JobRun,
  LoginResponse,
  ManualEvidence,
  MappingSuggestionResponse,
  MarketplaceFetchResponse,
  Overview,
  PluginInstance,
  PluginManifest,
  Role,
  User,
} from "./openapi.types";

const API_BASE = (process.env.NEXT_PUBLIC_API_URL ?? "").replace(/\/+$/, "");

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const token = typeof window !== "undefined" ? window.localStorage.getItem("sampati_token") : null;
  const headers = new Headers(init.headers);
  if (!headers.has("Content-Type") && init.body && !(init.body instanceof FormData)) {
    headers.set("Content-Type", "application/json");
  }
  if (token) {
    headers.set("Authorization", `Bearer ${token}`);
  }
  const resp = await fetch(`${API_BASE}${path}`, {
    ...init,
    headers,
    credentials: "include",
    cache: "no-store",
  });
  if (!resp.ok) {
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

export async function downloadWithAuth(path: string, fallbackName: string): Promise<void> {
  const token = typeof window !== "undefined" ? window.localStorage.getItem("sampati_token") : null;
  const resp = await fetch(`${API_BASE}${path}`, {
    credentials: "include",
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  });
  if (!resp.ok) {
    throw new ApiError(resp.status, `Download failed (${resp.status})`);
  }
  const blob = await resp.blob();
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = fallbackName;
  a.click();
  URL.revokeObjectURL(url);
}

export const api = {
  baseUrl: API_BASE,
  authStatus: () => request<AuthStatus>("/v1/auth/status"),
  bootstrap: (body: {
    org_name: string;
    entity_name: string;
    industry: string;
    admin_email: string;
    admin_name: string;
    admin_password: string;
  }) => request<LoginResponse>("/v1/auth/bootstrap", { method: "POST", body: JSON.stringify(body) }),
  login: (email: string, password: string) =>
    request<LoginResponse>("/v1/auth/login", { method: "POST", body: JSON.stringify({ email, password }) }),
  logout: () => request<{ ok: boolean }>("/v1/auth/logout", { method: "POST" }),
  changePassword: (current_password: string, new_password: string) =>
    request<LoginResponse>("/v1/auth/change-password", {
      method: "POST",
      body: JSON.stringify({ current_password, new_password }),
    }),
  me: () => request<User>("/v1/auth/me"),
  listUsers: () => request<User[]>("/v1/users"),
  createUser: (body: { email: string; full_name: string; password: string; role: Role }) =>
    request<User>("/v1/users", { method: "POST", body: JSON.stringify(body) }),
  updateUser: (
    id: string,
    body: { role?: Role; is_active?: boolean; full_name?: string; new_password?: string }
  ) => request<User>(`/v1/users/${id}`, { method: "PATCH", body: JSON.stringify(body) }),
  overview: () => request<Overview>("/v1/overview"),
  listControls: (framework?: string) =>
    request<Control[]>(`/v1/controls${framework ? `?framework=${encodeURIComponent(framework)}` : ""}`),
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
  listEvidence: () => request<EvidenceRecord[]>("/v1/evidence"),
  listManualEvidence: () => request<ManualEvidence[]>("/v1/evidence/manual"),
  createManualEvidence: (body: {
    control_id: string;
    title: string;
    document_ref: string;
    file_type: string;
    summary: string;
    expires_at?: string;
  }) => request<ManualEvidence>("/v1/evidence/manual", { method: "POST", body: JSON.stringify(body) }),
  uploadManualEvidence: (formData: FormData) =>
    request<ManualEvidence>("/v1/evidence/manual/upload", { method: "POST", body: formData }),
  listFindings: (params: URLSearchParams) =>
    request<Finding[]>(`/v1/findings${params.toString() ? `?${params.toString()}` : ""}`),
  getFinding: (id: string) => request<FindingDetail>(`/v1/findings/${id}`),
  updateFinding: (id: string, body: { owner_user_id?: string | null; triage_note?: string }) =>
    request<Finding>(`/v1/findings/${id}`, { method: "PATCH", body: JSON.stringify(body) }),
  recheckFinding: (id: string) => request<FindingDetail>(`/v1/findings/${id}/recheck`, { method: "POST" }),
  evaluateAll: () =>
    request<{ evaluated_controls: number; counts: Record<string, number> }>("/v1/findings/evaluate", {
      method: "POST",
    }),
  listExports: () => request<ExportRecord[]>("/v1/exports"),
  createExport: (format: "csv" | "json", framework?: string, status?: string) =>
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
