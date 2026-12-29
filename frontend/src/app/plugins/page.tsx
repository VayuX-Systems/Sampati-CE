"use client";

import React, { Suspense, useEffect, useRef, useState } from "react";
import { currentLocale, formatDateTime } from "@/i18n/locale";
import Link from "next/link";
import { useSearchParams } from "next/navigation";
import {
  Activity,
  AlertTriangle,
  Archive,
  CheckCircle2,
  Clock,
  ExternalLink,
  FileCode2,
  GitCommitHorizontal,
  KeyRound,
  Lock,
  Play,
  PlugZap,
  Plus,
  Power,
  RefreshCw,
  Search,
  Settings2,
  ShieldAlert,
  ShieldCheck,
  Store,
  Trash2,
  Upload,
} from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { SchemaConfigForm } from "@/components/SchemaConfigForm";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import {
  derivePublisherStatus,
  deriveQualityBadges,
  isReleaseReviewed,
  requiresInstallWarning,
  type BadgeTone,
} from "@/lib/marketplace-badges";
import { useDialogFocus } from "@/lib/use-dialog-focus";
import type {
  InstalledPluginRecord,
  JobRun,
  MarketplaceFetchResponse,
  MarketplaceListing,
  MarketplaceVersionEntry,
  PluginInstance,
  PluginManifest,
} from "@/lib/openapi.types";

function badgeClass(tone: BadgeTone): string {
  if (tone === "verified") return "border-emerald-200 bg-emerald-50 text-emerald-800";
  if (tone === "danger") return "border-rose-200 bg-rose-50 text-rose-800";
  if (tone === "warning") return "border-amber-200 bg-amber-50 text-amber-900";
  return "border-slate-200 bg-slate-100 text-slate-700";
}

function PluginsPageInner() {
  const searchParams = useSearchParams();
  const { hasRole } = useAuth();
  const [catalog, setCatalog] = useState<PluginManifest[]>([]);
  const [installedMeta, setInstalledMeta] = useState<Record<string, InstalledPluginRecord>>({});
  const [loadErrors, setLoadErrors] = useState<Array<Record<string, string>>>([]);
  const [instances, setInstances] = useState<PluginInstance[]>([]);
  const [jobs, setJobs] = useState<JobRun[]>([]);
  const [catalogFilter, setCatalogFilter] = useState<"all" | "platform" | "compliance">("all");
  const [marketplace, setMarketplace] = useState<MarketplaceFetchResponse | null>(null);
  const [mktLoading, setMktLoading] = useState(false);
  const [mktFilter, setMktFilter] = useState<
    "all" | "verified" | "unverified" | "platform" | "compliance"
  >("all");
  const [mktSearch, setMktSearch] = useState("");
  const [unverifiedTarget, setUnverifiedTarget] = useState<{
    listing: MarketplaceListing;
    versionEntry: MarketplaceVersionEntry;
  } | null>(null);
  const [unverifiedAccepted, setUnverifiedAccepted] = useState(false);
  const [detailTarget, setDetailTarget] = useState<{
    listing: MarketplaceListing;
    versionEntry: MarketplaceVersionEntry | null;
  } | null>(null);

  const [connecting, setConnecting] = useState<PluginManifest | null>(null);
  const [editingInstance, setEditingInstance] = useState<PluginInstance | null>(null);
  const [rotating, setRotating] = useState<PluginInstance | null>(null);
  const [rotateField, setRotateField] = useState("");
  const [rotateValue, setRotateValue] = useState("");
  const [uninstalling, setUninstalling] = useState<PluginManifest | null>(null);

  const [installOpen, setInstallOpen] = useState(Boolean(searchParams.get("install")));
  const [installTab, setInstallTab] = useState<"archive" | "yaml">(
    searchParams.get("install") === "yaml" ? "yaml" : "archive"
  );
  const [archiveFile, setArchiveFile] = useState<File | null>(null);
  const [archiveTrustAck, setArchiveTrustAck] = useState(false);
  const [yamlTrustAck, setYamlTrustAck] = useState(false);
  const archiveInputRef = useRef<HTMLInputElement | null>(null);
  const [manifestYaml, setManifestYaml] = useState("");
  const [controlsYaml, setControlsYaml] = useState("");

  const installTabRefs = useRef<Record<"archive" | "yaml", HTMLButtonElement | null>>({
    archive: null,
    yaml: null,
  });
  const handleInstallTabKeyDown = (
    e: React.KeyboardEvent<HTMLButtonElement>,
    current: "archive" | "yaml"
  ) => {
    const order: Array<"archive" | "yaml"> = ["archive", "yaml"];
    const idx = order.indexOf(current);
    let next: "archive" | "yaml" | null = null;
    if (e.key === "ArrowRight") next = order[(idx + 1) % order.length];
    else if (e.key === "ArrowLeft") next = order[(idx - 1 + order.length) % order.length];
    else if (e.key === "Home") next = order[0];
    else if (e.key === "End") next = order[order.length - 1];
    if (!next) return;
    e.preventDefault();
    setInstallTab(next);
    installTabRefs.current[next]?.focus();
  };

  const installDialogRef = useDialogFocus(installOpen, () => setInstallOpen(false));
  const unverifiedDialogRef = useDialogFocus(Boolean(unverifiedTarget), () => {
    setUnverifiedTarget(null);
    setUnverifiedAccepted(false);
  });
  const detailDialogRef = useDialogFocus(Boolean(detailTarget), () => setDetailTarget(null));
  const editInstanceDialogRef = useDialogFocus(Boolean(editingInstance), () =>
    setEditingInstance(null)
  );
  const uninstallDialogRef = useDialogFocus(Boolean(uninstalling), () => setUninstalling(null));
  const connectDialogRef = useDialogFocus(Boolean(connecting), () => setConnecting(null));
  const rotateDialogRef = useDialogFocus(Boolean(rotating), () => {
    setRotating(null);
    setRotateValue("");
  });

  const [busyId, setBusyId] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    try {
      const [cat, inst, jobRows] = await Promise.all([
        api.pluginCatalog(),
        api.pluginInstances(),
        api.listJobs(),
      ]);
      setCatalog(cat.plugins);
      const map: Record<string, InstalledPluginRecord> = {};
      for (const rec of cat.installed || []) {
        map[rec.plugin_id] = rec;
      }
      setInstalledMeta(map);
      setLoadErrors(cat.load_errors || []);
      setInstances(inst);
      setJobs(jobRows);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load plugins");
    }
  };

  const loadMarketplace = async () => {
    setMktLoading(true);
    try {
      setMarketplace(await api.marketplaceIndex());
    } catch (err) {
      setMarketplace({
        index_url: "",
        generated_at: null,
        security_policy: null,
        plugins: [],
        fetch_error: err instanceof Error ? err.message : "Failed reaching Marketplace index",
      });
    } finally {
      setMktLoading(false);
    }
  };

  useEffect(() => {
    load();
    loadMarketplace();
  }, []);

  const handleInstallFromMarketplace = async (
    listing: MarketplaceListing,
    version?: string,
    acknowledged = false
  ) => {
    const picked = pickMarketplaceVersion(listing, version);
    if (!picked) return;
    const warning = requiresInstallWarning(listing, picked);
    if (warning.required && !acknowledged) {
      setUnverifiedAccepted(false);
      setDetailTarget(null);
      setUnverifiedTarget({ listing, versionEntry: picked });
      return;
    }
    const allowUnverified = !warning.isReviewed;
    setBusyId(`mkt:${listing.plugin_id}`);
    setError(null);
    setMessage(null);
    try {
      const res = await api.installMarketplacePlugin(
        listing.plugin_id,
        picked.version,
        allowUnverified
      );
      setUnverifiedTarget(null);
      setUnverifiedAccepted(false);
      await load();
      const shortSha = res.installed.commit_sha ? res.installed.commit_sha.slice(0, 7) : "";
      setMessage(
        `${
          warning.isReviewed
            ? "Installed reviewed (unsigned) plugin"
            : "Installed unreviewed (unsigned) community plugin"
        } '${res.installed.name}' v${res.installed.version}${
          shortSha ? ` (@${shortSha})` : ""
        } persistently.`
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "Marketplace installation failed");
    } finally {
      setBusyId(null);
    }
  };

  const handleInstallArchive = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!archiveFile) return;
    if (!archiveTrustAck) {
      setError("Acknowledge same-OS-privileges risk before installing.");
      return;
    }
    setBusyId("install");
    setError(null);
    setMessage(null);
    try {
      const res = await api.installPluginArchive(archiveFile);
      setArchiveFile(null);
      setArchiveTrustAck(false);
      if (archiveInputRef.current) archiveInputRef.current.value = "";
      setInstallOpen(false);
      await load();
      setMessage(
        `Installed ${res.installed.plugin_type} plugin '${res.installed.name}' (${res.installed.plugin_id}) persistently to disk.`
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "Plugin archive installation failed");
    } finally {
      setBusyId(null);
    }
  };

  const handleInstallYaml = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!yamlTrustAck) {
      setError("Acknowledge pack trust and review notice before installing.");
      return;
    }
    setBusyId("install");
    setError(null);
    setMessage(null);
    try {
      const res = await api.installYamlCompliancePack({
        manifest_yaml: manifestYaml,
        controls_yaml: controlsYaml,
      });
      setManifestYaml("");
      setControlsYaml("");
      setYamlTrustAck(false);
      setInstallOpen(false);
      await load();
      setMessage(
        `Installed compliance pack '${res.installed.name}' with ${res.installed.control_count} control(s) persistently.`
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "YAML compliance pack installation failed");
    } finally {
      setBusyId(null);
    }
  };

  const handleToggleCatalogPlugin = async (p: PluginManifest, nextEnabled: boolean) => {
    setBusyId(`cat:${p.id}`);
    setError(null);
    setMessage(null);
    try {
      const res = await api.toggleInstalledPlugin(p.id, nextEnabled);
      await load();
      setMessage(
        nextEnabled
          ? `Enabled '${p.name}' (${res.synced_controls} active controls synced).`
          : `Disabled '${p.name}' persistently across restarts (${res.pruned_controls} controls paused).`
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed updating plugin state");
    } finally {
      setBusyId(null);
    }
  };

  const handleConfirmUninstall = async () => {
    if (!uninstalling) return;
    const target = uninstalling;
    setBusyId(`cat:${target.id}`);
    setError(null);
    setMessage(null);
    try {
      const res = await api.uninstallPlugin(target.id);
      setUninstalling(null);
      await load();
      setMessage(
        `Removed '${target.name}' (${res.uninstalled}) permanently from disk (${res.pruned_controls} controls pruned; immutable evidence preserved).`
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed uninstalling plugin");
    } finally {
      setBusyId(null);
    }
  };

  const handleConnect = async (payload: {
    display_name: string;
    config: Record<string, unknown>;
    secrets: Record<string, string>;
  }) => {
    if (!connecting) return;
    setBusyId("connect");
    try {
      await api.createPluginInstance({
        plugin_id: connecting.id,
        ...payload,
      });
      setConnecting(null);
      setMessage(`Connected ${connecting.name}. Secrets encrypted with AES-256-GCM at rest.`);
      await load();
    } finally {
      setBusyId(null);
    }
  };

  const handleTest = async (id: string) => {
    setBusyId(id);
    setError(null);
    setMessage(null);
    try {
      const res = await api.testPluginInstance(id);
      if (res.ok) {
        setMessage(`Health check OK: ${res.message}`);
      } else {
        setError(`Health check FAILED: ${res.message}`);
      }
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Health test failed");
    } finally {
      setBusyId(null);
    }
  };

  const handleCollect = async (id: string, mode: "sync" | "queue" = "sync") => {
    setBusyId(id);
    setError(null);
    setMessage(null);
    try {
      const res = await api.collectPluginInstance(id, mode);
      if (res.status === "failed") {
        setError("Collection failed. Inspect job details below.");
      } else if (mode === "queue") {
        setMessage(`Queued background collection job ${res.job_run_id.slice(0, 8)}...`);
      } else {
        setMessage(`Collection ${res.status}. Findings updated deterministically.`);
      }
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Collection failed");
    } finally {
      setBusyId(null);
    }
  };

  const handleEditInstance = async (payload: {
    display_name: string;
    config: Record<string, unknown>;
    secrets: Record<string, string>;
    schedule_cron?: string | null;
  }) => {
    if (!editingInstance) return;
    setBusyId(editingInstance.id);
    try {
      await api.updatePluginInstance(editingInstance.id, {
        display_name: payload.display_name,
        config: payload.config,
        schedule_cron: payload.schedule_cron ?? null,
      });
      setEditingInstance(null);
      setMessage(`Updated configuration for ${payload.display_name}.`);
      await load();
    } finally {
      setBusyId(null);
    }
  };

  const handleToggleEnabled = async (inst: PluginInstance) => {
    setBusyId(inst.id);
    setError(null);
    try {
      await api.updatePluginInstance(inst.id, { enabled: !inst.enabled });
      setMessage(`${inst.display_name} ${inst.enabled ? "disabled" : "enabled"}.`);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to toggle plugin");
    } finally {
      setBusyId(null);
    }
  };

  const handleRotateSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!rotating || !rotateField || !rotateValue) return;
    setBusyId(rotating.id);
    setError(null);
    try {
      await api.rotatePluginSecret(rotating.id, rotateField, rotateValue);
      setMessage(`Rotated secret '${rotateField}' for ${rotating.display_name}.`);
      setRotating(null);
      setRotateValue("");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Secret rotation failed");
    } finally {
      setBusyId(null);
    }
  };

  const handleSyncPlugins = async () => {
    setBusyId("sync");
    setError(null);
    setMessage(null);
    try {
      const res = await api.syncPlugins();
      setMessage(
        `Reconciled plugins: ${res.synced_controls} active controls synced, ${res.pruned_controls} stale controls pruned.`
      );
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Plugin sync failed");
    } finally {
      setBusyId(null);
    }
  };

  const handleDelete = async (id: string) => {
    setBusyId(id);
    setError(null);
    try {
      await api.deletePluginInstance(id);
      setMessage("Plugin connection removed (immutable evidence history preserved).");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Delete failed");
    } finally {
      setBusyId(null);
    }
  };

  const mktById: Record<string, MarketplaceListing> = {};
  for (const item of marketplace?.plugins ?? []) {
    mktById[item.plugin_id] = item;
  }

  const catalogById: Record<string, PluginManifest> = {};
  for (const p of catalog) {
    catalogById[p.id] = p;
  }

  const pickMarketplaceVersion = (
    listing: MarketplaceListing,
    requested?: string
  ): MarketplaceVersionEntry | undefined => {
    if (requested) return listing.versions.find((v) => v.version === requested);
    if (listing.latest_verified_version) {
      const verifiedMatch = listing.versions.find(
        (v) => v.version === listing.latest_verified_version
      );
      if (verifiedMatch) return verifiedMatch;
    }
    return (
      listing.versions.find((v) => v.verification.status === "pending") ?? listing.versions[0]
    );
  };

  const revokedInstalled = Object.values(installedMeta).filter((rec) => {
    const entry = mktById[rec.plugin_id]?.versions.find((v) => v.version === rec.version);
    return entry?.verification.status === "revoked";
  });

  const visibleCatalog = catalog.filter(
    (p) => catalogFilter === "all" || p.plugin_type === catalogFilter
  );

  const visibleMarketplace = (marketplace?.plugins ?? []).filter((item) => {
    const activeVer = pickMarketplaceVersion(item);
    const isReviewed = isReleaseReviewed(item, activeVer ?? null);
    const isRevoked = activeVer?.verification.status === "revoked";
    if (mktFilter === "platform" && item.plugin_type !== "platform") return false;
    if (mktFilter === "compliance" && item.plugin_type !== "compliance") return false;
    if (mktFilter === "verified" && !isReviewed) return false;
    if (mktFilter === "unverified" && (isReviewed || isRevoked)) return false;
    const q = mktSearch.trim().toLowerCase();
    if (!q) return true;
    return (
      item.plugin_id.toLowerCase().includes(q) ||
      item.name.toLowerCase().includes(q) ||
      item.description.toLowerCase().includes(q) ||
      (item.framework ?? "").toLowerCase().includes(q)
    );
  });

  return (
    <AppShell>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-extrabold tracking-tight text-navy-900">
            {t("plugins.title")}
          </h1>
          <p className="mt-1 text-sm text-slate-600">{t("plugins.subtitle")}</p>
        </div>
        {hasRole("admin") && (
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              disabled={busyId === "sync"}
              onClick={handleSyncPlugins}
              className="inline-flex items-center gap-2 rounded-xl border border-navy-200 bg-white px-3.5 py-2 text-xs font-semibold text-navy-800 shadow-2xs transition hover:bg-navy-50 disabled:opacity-60"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${busyId === "sync" ? "animate-spin" : ""}`}
                aria-hidden="true"
              />
              Sync &amp; prune plugins
            </button>
            <button
              type="button"
              onClick={() => {
                setInstallTab("archive");
                setArchiveFile(null);
                setError(null);
                setMessage(null);
                setInstallOpen(true);
              }}
              className="inline-flex items-center gap-2 rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white shadow-sm transition hover:bg-navy-700"
            >
              <Plus className="h-4 w-4 text-saffron-300" aria-hidden="true" />
              Install Plugin
            </button>
          </div>
        )}
      </div>

      {loadErrors.length > 0 && (
        <div
          role="alert"
          className="mt-4 rounded-xl border border-amber-200 bg-amber-50 px-4 py-3 text-xs text-amber-900"
        >
          <strong>Plugin load errors:</strong>{" "}
          {loadErrors.map((le) => `${le.plugin || le.name || "unknown"}: ${le.error}`).join(" | ")}
        </div>
      )}

      {revokedInstalled.length > 0 && (
        <div
          role="alert"
          className="mt-4 flex items-start gap-2.5 rounded-xl border border-rose-300 bg-rose-50 px-4 py-3 text-xs text-rose-900"
        >
          <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-rose-600" aria-hidden="true" />
          <div>
            <strong>Security Advisory — Revoked Plugin Installed:</strong>{" "}
            {revokedInstalled
              .map((r) => `${r.name} (${r.plugin_id} v${r.version})`)
              .join(", ")}{" "}
            has been revoked in the Marketplace index. Disable or remove it immediately below.
          </div>
        </div>
      )}

      {message && (
        <div
          role="status"
          className="mt-4 flex items-center gap-2 rounded-xl border border-emerald-200 bg-emerald-50 px-4 py-3 text-sm font-medium text-emerald-800"
        >
          <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600" aria-hidden="true" />
          <span>{message}</span>
        </div>
      )}
      {error && (
        <div
          role="alert"
          className="mt-4 rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800"
        >
          {error}
        </div>
      )}

      <section className="mt-6">
        <div className="flex items-center gap-2">
          <h2 className="text-base font-bold tracking-tight text-navy-900">
            {t("plugins.instancesHeading")}
          </h2>
          <span className="tabular-nums rounded-full bg-navy-100 px-2 py-0.5 text-[11px] font-bold text-navy-800">
            {instances.length}
          </span>
        </div>

        {instances.length === 0 ? (
          <div className="mt-3 flex flex-col items-center rounded-2xl border border-dashed border-slate-300 bg-white p-8 text-center shadow-card">
            <PlugZap className="h-8 w-8 text-slate-400" aria-hidden="true" />
            <p className="mt-2 max-w-md text-sm text-slate-600">
              No platform plugin connections configured yet. Install and connect a platform plugin below to start collecting evidence.
            </p>
          </div>
        ) : (
          <div className="mt-3 grid gap-4 md:grid-cols-2">
            {instances.map((inst) => (
              <div
                key={inst.id}
                className={`rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card transition hover:shadow-card-hover ${
                  inst.enabled ? "" : "opacity-75"
                }`}
              >
                <div className="flex items-start justify-between gap-2">
                  <div>
                    <h3 className="flex items-center gap-2 font-bold text-navy-900">
                      <span>{inst.display_name}</span>
                      {!inst.enabled && (
                        <span className="rounded bg-slate-200 px-1.5 py-0.5 text-[10px] font-bold uppercase text-slate-600">
                          Paused
                        </span>
                      )}
                    </h3>
                    <div className="mt-0.5 font-mono text-xs text-slate-500">
                      {inst.plugin_id} v{inst.plugin_version}
                    </div>
                  </div>
                  <span
                    className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-semibold capitalize ${
                      inst.status === "healthy"
                        ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-800"
                        : inst.status === "partial" || inst.status === "degraded"
                          ? "border-amber-500/30 bg-amber-500/10 text-amber-800"
                          : inst.status === "error"
                            ? "border-rose-500/30 bg-rose-500/10 text-rose-800"
                            : "border-slate-300 bg-slate-100 text-slate-700"
                    }`}
                  >
                    <span
                      className={`h-1.5 w-1.5 rounded-full ${
                        inst.status === "healthy"
                          ? "bg-emerald-500"
                          : inst.status === "error"
                            ? "bg-rose-500"
                            : "bg-amber-500"
                      }`}
                      aria-hidden="true"
                    />
                    {inst.status}
                  </span>
                </div>

                {inst.last_error && (
                  <p className="mt-2.5 rounded-xl border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700">
                    {inst.last_error}
                  </p>
                )}

                <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-slate-500">
                  <span className="inline-flex items-center gap-1">
                    <Lock className="h-3 w-3 text-emerald-600" aria-hidden="true" />
                    Secrets encrypted:{" "}
                    <strong className="font-mono text-navy-700">
                      {inst.configured_secret_fields.join(", ") || "none"}
                    </strong>
                  </span>
                  <span>·</span>
                  <span className="tabular-nums">
                    Last collected:{" "}
                    {inst.last_collected_at
                      ? formatDateTime(currentLocale(), inst.last_collected_at)
                      : "never"}
                  </span>
                </div>

                {hasRole("editor") && (
                  <div className="mt-4 flex flex-wrap items-center gap-2 border-t border-slate-100 pt-3.5">
                    <button
                      type="button"
                      disabled={busyId === inst.id}
                      onClick={() => handleTest(inst.id)}
                      className="inline-flex items-center gap-1.5 rounded-xl border border-slate-300 bg-white px-3 py-1.5 text-xs font-semibold text-navy-800 transition hover:bg-slate-50 disabled:opacity-60"
                    >
                      <Activity className="h-3.5 w-3.5 text-navy-600" aria-hidden="true" />
                      {t("plugins.testHealth")}
                    </button>
                    <button
                      type="button"
                      disabled={busyId === inst.id}
                      onClick={() => handleCollect(inst.id, "sync")}
                      className="inline-flex items-center gap-1.5 rounded-xl bg-navy-600 px-3 py-1.5 text-xs font-semibold text-white shadow-2xs transition hover:bg-navy-700 disabled:opacity-60"
                    >
                      <Play className="h-3.5 w-3.5 text-saffron-300" aria-hidden="true" />
                      {t("plugins.collectNow")}
                    </button>
                    <button
                      type="button"
                      disabled={busyId === inst.id}
                      onClick={() => handleCollect(inst.id, "queue")}
                      aria-label={`Queue background collection job for ${inst.display_name}`}
                      title="Enqueue asynchronous background worker job"
                      className="inline-flex items-center gap-1 rounded-xl border border-navy-200 bg-navy-50 px-2.5 py-1.5 text-xs font-semibold text-navy-700 transition hover:bg-navy-100 disabled:opacity-60"
                    >
                      <Clock className="h-3.5 w-3.5" aria-hidden="true" />
                      Queue
                    </button>
                    {hasRole("admin") && (
                      <>
                        {catalogById[inst.plugin_id] && (
                          <button
                            type="button"
                            disabled={busyId === inst.id}
                            onClick={() => setEditingInstance(inst)}
                            className="inline-flex items-center gap-1 rounded-xl border border-slate-300 bg-white px-2.5 py-1.5 text-xs font-semibold text-navy-800 transition hover:bg-slate-50"
                          >
                            <Settings2 className="h-3.5 w-3.5" aria-hidden="true" />
                            Configure
                          </button>
                        )}
                        {inst.configured_secret_fields.length > 0 && (
                          <button
                            type="button"
                            disabled={busyId === inst.id}
                            onClick={() => {
                              setRotating(inst);
                              setRotateField(inst.configured_secret_fields[0]);
                            }}
                            className="inline-flex items-center gap-1 rounded-xl border border-saffron-300 bg-saffron-50 px-2.5 py-1.5 text-xs font-semibold text-saffron-700 transition hover:bg-saffron-100"
                          >
                            <KeyRound className="h-3.5 w-3.5" aria-hidden="true" />
                            {t("plugins.rotateSecret")}
                          </button>
                        )}
                        <button
                          type="button"
                          disabled={busyId === inst.id}
                          onClick={() => handleToggleEnabled(inst)}
                          aria-label={inst.enabled ? `Pause ${inst.display_name}` : `Resume ${inst.display_name}`}
                          className="inline-flex items-center gap-1 rounded-xl border border-slate-300 px-2.5 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50"
                        >
                          <Power className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                        <button
                          type="button"
                          disabled={busyId === inst.id}
                          onClick={() => handleDelete(inst.id)}
                          aria-label={`Delete ${inst.display_name}`}
                          className="ml-auto inline-flex items-center gap-1 rounded-xl border border-rose-200 px-2.5 py-1.5 text-xs font-medium text-rose-700 hover:bg-rose-50"
                        >
                          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      </>
                    )}
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="mt-8">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <h2 className="text-base font-bold tracking-tight text-navy-900">
              {t("plugins.catalogHeading")}
            </h2>
            <span className="tabular-nums rounded-full bg-navy-100 px-2 py-0.5 text-[11px] font-bold text-navy-800">
              {visibleCatalog.length}
            </span>
          </div>

          <div
            role="group"
            aria-label="Filter installed plugins by type"
            className="inline-flex rounded-xl border border-slate-200 bg-white p-1 shadow-2xs"
          >
            {(["all", "platform", "compliance"] as const).map((kind) => (
              <button
                key={kind}
                type="button"
                aria-pressed={catalogFilter === kind}
                onClick={() => setCatalogFilter(kind)}
                className={`rounded-lg px-3 py-1 text-xs font-semibold capitalize transition ${
                  catalogFilter === kind
                    ? "bg-navy-600 text-white"
                    : "text-slate-600 hover:text-navy-900"
                }`}
              >
                {kind}
              </button>
            ))}
          </div>
        </div>

        {visibleCatalog.length === 0 ? (
          <div className="mt-3 flex flex-col items-center rounded-2xl border border-dashed border-slate-300 bg-white p-8 text-center text-sm text-slate-600 shadow-card">
            <Archive className="h-8 w-8 text-slate-400" aria-hidden="true" />
            <p className="mt-2 max-w-md">
              No {catalogFilter === "all" ? "" : `${catalogFilter} `}plugins installed yet. Use{" "}
              <strong>Install Plugin</strong> to upload a <code className="font-mono">.tar.gz</code>/
              <code className="font-mono">.zip</code> package or declarative YAML compliance pack — installed plugins persist across restarts until manually removed.
            </p>
            {hasRole("admin") && (
              <button
                type="button"
                onClick={() => setInstallOpen(true)}
                className="mt-4 inline-flex items-center gap-1.5 rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white hover:bg-navy-700"
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                Install Plugin
              </button>
            )}
          </div>
        ) : (
          <div className="mt-3 grid gap-4 md:grid-cols-2">
            {visibleCatalog.map((p) => {
              const meta = installedMeta[p.id];
              const isEnabled = meta ? meta.enabled : true;
              return (
                <div
                  key={p.id}
                  className={`flex flex-col rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card transition hover:border-navy-200 hover:shadow-card-hover ${
                    isEnabled ? "" : "opacity-75"
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div>
                      <h3 className="font-bold text-navy-900">{p.name}</h3>
                      <div className="mt-0.5 font-mono text-xs text-slate-500">
                        {p.id} · v{p.version} · {p.license}
                      </div>
                    </div>
                    <div className="flex flex-col items-end gap-1">
                      <span className="rounded-md bg-navy-50 px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-navy-700">
                        {p.plugin_type}
                      </span>
                      <span
                        className={`rounded-md px-2 py-0.5 text-[10px] font-bold uppercase ${
                          isEnabled
                            ? "bg-emerald-50 text-emerald-700"
                            : "bg-slate-100 text-slate-600"
                        }`}
                      >
                        {isEnabled ? "Active" : "Disabled"}
                      </span>
                    </div>
                  </div>
                  <p className="mt-2.5 flex-1 text-xs leading-relaxed text-slate-600">
                    {p.description}
                  </p>
                  <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-lg bg-slate-50 px-2.5 py-1.5 font-mono text-[11px] text-slate-600">
                    <span className="min-w-0 break-words leading-relaxed">
                      {p.plugin_type === "platform"
                        ? `Emits: ${p.provides_evidence_types.join(", ")}`
                        : `Framework: ${p.framework} v${p.framework_version}${
                            meta ? ` (${meta.control_count} controls)` : ""
                          }`}
                    </span>
                    {meta && (() => {
                        const isMkt =
                          meta.source === "marketplace" || meta.source === "marketplace_unverified";
                        const mktListing = mktById[p.id];
                        const mktVer =
                          mktListing?.versions.find((v) => v.version === p.version) ?? null;
                        const hasRegistryAttestation = Boolean(mktListing && mktVer);
                        const installedReviewed = hasRegistryAttestation
                          ? isReleaseReviewed(mktListing, mktVer)
                          : null;
                        return (
                        <span
                          className={`inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[10px] font-semibold ${
                            isMkt
                              ? installedReviewed === true
                                ? "bg-emerald-50 text-emerald-700"
                                : installedReviewed === false
                                  ? "bg-amber-50 text-amber-800"
                                  : "bg-slate-100 text-slate-600"
                              : "bg-white text-navy-600"
                          }`}
                        >
                          {isMkt ? (
                            installedReviewed === true ? (
                              <>
                                <ShieldCheck className="h-3 w-3" aria-hidden="true" />
                                Marketplace Reviewed
                                {meta.commit_sha ? ` @${meta.commit_sha.slice(0, 7)}` : ""}
                              </>
                            ) : installedReviewed === false ? (
                              <>
                                <AlertTriangle className="h-3 w-3" aria-hidden="true" />
                                Marketplace Unreviewed
                                {meta.commit_sha ? ` @${meta.commit_sha.slice(0, 7)}` : ""}
                              </>
                            ) : (
                              <>
                                Marketplace
                                {meta.commit_sha ? ` @${meta.commit_sha.slice(0, 7)}` : ""}
                              </>
                            )
                          ) : meta.source === "ui_archive" ? (
                            "UI Archive"
                          ) : meta.source === "ui_yaml" ? (
                            "YAML Pack"
                          ) : (
                            "Disk"
                          )}
                        </span>
                        );
                      })()}
                  </div>
                  {(meta?.source === "marketplace" || meta?.source === "marketplace_unverified") &&
                    mktById[p.id]?.latest_verified_version &&
                    mktById[p.id].latest_verified_version !== p.version &&
                    hasRole("admin") && (
                      <div className="mt-2.5 flex items-center justify-between gap-2 rounded-xl border border-saffron-200 bg-saffron-50 px-3 py-2 text-xs text-saffron-700">
                        <span>
                          Re-verified Marketplace release{" "}
                          <strong className="font-mono">
                            v{mktById[p.id].latest_verified_version}
                          </strong>{" "}
                          available
                        </span>
                        <button
                          type="button"
                          disabled={busyId === `mkt:${p.id}`}
                          onClick={() => handleInstallFromMarketplace(mktById[p.id])}
                          className="rounded-lg bg-navy-600 px-2.5 py-1 text-[11px] font-semibold text-white hover:bg-navy-700"
                        >
                          {busyId === `mkt:${p.id}`
                            ? "Verifying..."
                            : `Update to v${mktById[p.id].latest_verified_version}`}
                        </button>
                      </div>
                    )}

                  <div className="mt-4 flex flex-wrap items-center gap-2">
                    {p.plugin_type === "platform" && hasRole("admin") && (
                      <button
                        type="button"
                        disabled={!isEnabled}
                        onClick={() => setConnecting(p)}
                        className="rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white shadow-2xs transition hover:bg-navy-700 disabled:opacity-50"
                      >
                        {t("plugins.connect")}
                      </button>
                    )}
                    {p.plugin_type === "compliance" && p.framework && (
                      <Link
                        href={`/controls?framework=${encodeURIComponent(p.framework)}`}
                        className="inline-flex items-center gap-1.5 rounded-xl border border-navy-200 bg-navy-50 px-3 py-1.5 text-xs font-semibold text-navy-700 transition hover:bg-navy-100"
                      >
                        <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" />
                        View controls
                      </Link>
                    )}
                    {hasRole("admin") && (
                      <>
                        <button
                          type="button"
                          disabled={busyId === `cat:${p.id}`}
                          onClick={() => handleToggleCatalogPlugin(p, !isEnabled)}
                          className="inline-flex items-center gap-1 rounded-xl border border-slate-300 bg-white px-3 py-1.5 text-xs font-semibold text-slate-700 transition hover:bg-slate-50"
                        >
                          <Power className="h-3.5 w-3.5" aria-hidden="true" />
                          {isEnabled ? "Disable" : "Enable"}
                        </button>
                        {(!meta || meta.removable) && (
                          <button
                            type="button"
                            disabled={busyId === `cat:${p.id}`}
                            onClick={() => setUninstalling(p)}
                            aria-label={`Uninstall ${p.name}`}
                            className="ml-auto inline-flex items-center gap-1 rounded-xl border border-rose-200 px-2.5 py-1.5 text-xs font-semibold text-rose-700 transition hover:bg-rose-50"
                          >
                            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                            Remove
                          </button>
                        )}
                      </>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      <section className="mt-8 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <Store className="h-4 w-4 text-saffron-600" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-navy-900">
                {t("plugins.marketplaceHeading")}
              </h2>
              <span className="inline-flex items-center gap-1 rounded-full bg-emerald-50 px-2.5 py-0.5 text-[11px] font-semibold text-emerald-700">
                <ShieldCheck className="h-3 w-3" aria-hidden="true" />
                Commit SHA + SHA-256 Pinned
              </span>
            </div>
            <p className="mt-1 text-xs text-slate-600">
              {t("plugins.marketplaceSubtitle")} Every plugin update requires maintainer re-verification of the exact Git commit SHA and release checksum.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative">
              <Search
                className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-slate-500"
                aria-hidden="true"
              />
              <input
                type="search"
                aria-label="Search Marketplace plugins"
                placeholder="Search Marketplace..."
                value={mktSearch}
                onChange={(e) => setMktSearch(e.target.value)}
                className="w-48 rounded-xl border border-slate-200 bg-slate-50/60 py-1.5 pl-8 pr-3 text-xs text-navy-900 focus:bg-white"
              />
            </div>
              <div
                role="group"
                aria-label="Filter Marketplace plugins"
                className="inline-flex flex-wrap rounded-xl border border-slate-200 bg-slate-50 p-0.5"
              >
                {(["all", "verified", "unverified", "platform", "compliance"] as const).map(
                  (kind) => (
                    <button
                      key={kind}
                      type="button"
                      aria-pressed={mktFilter === kind}
                      onClick={() => setMktFilter(kind)}
                      className={`rounded-lg px-2.5 py-1 text-[11px] font-semibold capitalize transition ${
                        mktFilter === kind
                          ? "bg-navy-600 text-white"
                          : "text-slate-600 hover:text-navy-900"
                      }`}
                    >
                      {kind}
                    </button>
                  )
                )}
              </div>
              <button
                type="button"
                disabled={mktLoading}
                onClick={loadMarketplace}
                className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-semibold text-navy-700 hover:bg-slate-50 disabled:opacity-60"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${mktLoading ? "animate-spin" : ""}`}
                  aria-hidden="true"
                />
                Refresh
              </button>
            </div>
          </div>

          <div className="mt-3 rounded-xl border border-slate-200/80 bg-slate-50 px-3.5 py-2.5 text-[11px] leading-relaxed text-slate-600">
            <strong className="text-navy-900">Community &amp; Independent Plugins (AS-IS):</strong>{" "}
            Every listing pins an exact release version, 40-char Git commit SHA, and SHA-256 artifact checksum. Third-party plugins run under their authors&apos; licenses with zero warranty or liability by VayuX Systems LLP.
          </div>

          {marketplace?.enabled === false ? (
            <div className="mt-4 rounded-xl border border-slate-200 bg-slate-50 px-4 py-3 text-xs text-slate-600">
              Remote Marketplace discovery is disabled (`SAMPATI_MARKETPLACE_ENABLED=false`). Install verified bundles or YAML packs directly via <strong>Install Plugin</strong>.
            </div>
          ) : marketplace?.fetch_error ? (
            <div className="mt-4 rounded-xl border border-amber-200 bg-amber-50 px-4 py-3 text-xs text-amber-900">
              Marketplace index unreachable right now ({marketplace.fetch_error}). You can still install local plugin archives or YAML compliance packs directly above.
            </div>
          ) : visibleMarketplace.length === 0 ? (
            <div className="mt-4 flex flex-col items-center rounded-xl border border-dashed border-slate-200 bg-slate-50/50 p-7 text-center">
              <Store className="h-7 w-7 text-slate-400" aria-hidden="true" />
              <p className="mt-2 max-w-lg text-xs leading-relaxed text-slate-600">
                {mktSearch || mktFilter !== "all"
                  ? "No Marketplace plugins match your current filter."
                  : "No community plugins published in this Marketplace index yet. Built a plugin with @sampati/sdk or sampati-sdk? Submit it in one command (`sampati-sdk marketplace submit`) with your pinned commit SHA and SHA-256 digest."}
              </p>
              <a
                href="https://github.com/VayuX-Systems/sampati-plugin-sdk/tree/main/marketplace"
                target="_blank"
                rel="noreferrer"
                className="mt-3 inline-flex items-center gap-1.5 rounded-lg border border-navy-200 bg-white px-3 py-1.5 text-xs font-semibold text-navy-700 hover:bg-navy-50"
              >
                Submit or browse sampati-sdk Marketplace
                <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
              </a>
            </div>
          ) : (
            <div className="mt-4 grid gap-4 md:grid-cols-2">
              {visibleMarketplace.map((item) => {
                const verEntry = pickMarketplaceVersion(item);
                const status = verEntry?.verification.status ?? "pending";
                const isReviewed = isReleaseReviewed(item, verEntry ?? null);
                const isRevoked = status === "revoked";
                const installed = installedMeta[item.plugin_id];
                const isSameInstalled = installed && verEntry && installed.version === verEntry.version;
                const publisher = derivePublisherStatus(item, verEntry ?? null);
                const badges = deriveQualityBadges(item, verEntry ?? null);
                return (
                  <div
                    key={item.plugin_id}
                    className={`flex flex-col rounded-2xl border p-4 transition hover:bg-white ${
                      isRevoked
                        ? "border-rose-300 bg-rose-50/40"
                        : isReviewed
                          ? "border-slate-200/80 bg-slate-50/40 hover:border-navy-200"
                          : "border-amber-200 bg-amber-50/30 hover:border-amber-300"
                    }`}
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div>
                        <h3 className="text-sm font-bold text-navy-900">{item.name}</h3>
                        <div className="mt-0.5 flex flex-wrap items-center gap-1.5 font-mono text-[11px] text-slate-500">
                          <span>
                            {item.plugin_id} · {item.license} · by{" "}
                            {publisher.url ? (
                              <a
                                href={publisher.url}
                                target="_blank"
                                rel="noreferrer"
                                className="font-semibold text-navy-700 hover:underline"
                              >
                                {item.author.name}
                              </a>
                            ) : (
                              item.author.name
                            )}
                          </span>
                          {publisher.label && (
                            <span
                              title={publisher.criteria}
                              aria-label={`${publisher.label}: ${publisher.criteria}`}
                              className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 font-sans text-[10px] font-semibold ${
                                publisher.verified
                                  ? "border-emerald-200 bg-emerald-50 text-emerald-800"
                                  : "border-slate-200 bg-slate-100 text-slate-600"
                              }`}
                            >
                              {publisher.verified ? (
                                <CheckCircle2 className="h-3 w-3" aria-hidden="true" />
                              ) : (
                                <AlertTriangle className="h-3 w-3" aria-hidden="true" />
                              )}
                              {publisher.label}
                            </span>
                          )}
                        </div>
                      </div>
                      <span className="rounded-md bg-navy-50 px-2 py-0.5 text-[10px] font-bold uppercase text-navy-700">
                        {item.plugin_type}
                      </span>
                    </div>
                    <div
                      className="mt-2.5 flex flex-wrap gap-1.5"
                      aria-label="Marketplace quality badges"
                    >
                      {badges.map((badge) => (
                        <span
                          key={badge.id}
                          title={badge.criteria}
                          aria-label={`${badge.label}: ${badge.criteria}`}
                          className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${badgeClass(badge.tone)}`}
                        >
                          {badge.label}
                        </span>
                      ))}
                    </div>
                    <p className="mt-2 flex-1 text-xs leading-relaxed text-slate-600">
                      {item.description}
                    </p>
                    {!isReviewed && !isRevoked && (
                      <div className="mt-2.5 flex items-start gap-2 rounded-lg border border-amber-300/80 bg-amber-50 px-3 py-2 text-[11px] text-amber-900">
                        <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-600" aria-hidden="true" />
                        <span>
                          <strong>Unreviewed &amp; unsigned plugin:</strong> Incomplete or pending maintainer review. Inspect the pinned source commit before installing.
                        </span>
                      </div>
                    )}
                    {isRevoked && (
                      <div className="mt-2.5 flex items-start gap-2 rounded-lg border border-rose-300 bg-rose-50 px-3 py-2 text-[11px] text-rose-900">
                        <ShieldAlert className="mt-0.5 h-3.5 w-3.5 shrink-0 text-rose-600" aria-hidden="true" />
                        <span>
                          <strong>Revoked:</strong> Blocked from installation by maintainers.
                        </span>
                      </div>
                    )}
                    {verEntry && (
                      <div className="mt-3 space-y-1 rounded-lg border border-slate-200/80 bg-white px-3 py-2 font-mono text-[11px] text-slate-600">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          {isReviewed ? (
                            <span className="inline-flex items-center gap-1 font-semibold text-emerald-700">
                              <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" />
                              Reviewed v{verEntry.version}
                            </span>
                          ) : isRevoked ? (
                            <span className="inline-flex items-center gap-1 font-semibold text-rose-700">
                              <ShieldAlert className="h-3.5 w-3.5" aria-hidden="true" />
                              Revoked v{verEntry.version}
                            </span>
                          ) : (
                            <span className="inline-flex items-center gap-1 font-semibold text-amber-700">
                              <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
                              Unreviewed v{verEntry.version}
                            </span>
                          )}
                          <span className="inline-flex items-center gap-1 text-slate-500">
                            <GitCommitHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
                            {verEntry.commit_sha.slice(0, 12)}
                          </span>
                        </div>
                        <div className="truncate text-[10px] text-slate-500">
                          SHA-256: {verEntry.artifact_sha256}
                        </div>
                      </div>
                    )}
                    <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
                      <div className="flex flex-wrap items-center gap-3">
                        <button
                          type="button"
                          onClick={() => setDetailTarget({ listing: item, versionEntry: verEntry ?? null })}
                          className="text-xs font-semibold text-navy-700 hover:underline"
                        >
                          View details
                        </button>
                        <a
                          href={
                            verEntry
                              ? `${item.repository.replace(/\/$/, "")}/tree/${verEntry.commit_sha}`
                              : item.repository
                          }
                          target="_blank"
                          rel="noreferrer"
                          className="inline-flex items-center gap-1 text-xs font-semibold text-navy-700 hover:underline"
                        >
                          Inspect pinned commit
                          <ExternalLink className="h-3 w-3" aria-hidden="true" />
                        </a>
                      </div>
                      {hasRole("admin") && verEntry && !isRevoked && (
                        <button
                          type="button"
                          disabled={Boolean(isSameInstalled) || busyId === `mkt:${item.plugin_id}`}
                          onClick={() => handleInstallFromMarketplace(item, verEntry.version)}
                          className={`inline-flex items-center gap-1.5 rounded-xl px-3.5 py-1.5 text-xs font-semibold transition disabled:bg-slate-200 disabled:text-slate-600 ${
                            isReviewed
                              ? "bg-navy-600 text-white hover:bg-navy-700"
                              : "border border-amber-400 bg-amber-100 text-amber-950 hover:bg-amber-200"
                          }`}
                        >
                          {isSameInstalled
                            ? `Installed v${verEntry.version}`
                            : busyId === `mkt:${item.plugin_id}`
                              ? "Verifying & Installing..."
                              : !isReviewed
                                ? `Install Unreviewed v${verEntry.version}`
                                : installed
                                  ? `Update to v${verEntry.version}`
                                  : `Install v${verEntry.version}`}
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
      </section>

      <section className="mt-8 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-card">
        <h2 className="text-base font-bold tracking-tight text-navy-900">
          Recent collection &amp; evaluation jobs
        </h2>
        {jobs.length === 0 ? (
          <p className="mt-2 text-xs text-slate-500">No job runs recorded yet.</p>
        ) : (
          <div className="mt-3 overflow-x-auto">
            <table className="w-full text-left text-xs">
              <caption className="sr-only">Recent collection and evaluation jobs</caption>
              <thead className="border-b border-slate-200 text-[11px] font-bold uppercase tracking-wider text-slate-500">
                <tr>
                  <th scope="col" className="py-2.5 pr-4">Type</th>
                  <th scope="col" className="py-2.5 pr-4">Status</th>
                  <th scope="col" className="py-2.5 pr-4">Attempts</th>
                  <th scope="col" className="py-2.5 pr-4">Created</th>
                  <th scope="col" className="py-2.5">Error</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-100">
                {jobs.slice(0, 15).map((j) => (
                  <tr key={j.id}>
                    <td className="py-2.5 pr-4 font-mono font-semibold text-navy-700">
                      {j.job_type}
                    </td>
                    <td className="py-2.5 pr-4">
                      <span
                        className={`inline-flex rounded-full px-2 py-0.5 text-[11px] font-semibold capitalize ${
                          j.status === "succeeded"
                            ? "bg-emerald-50 text-emerald-700"
                            : j.status === "failed"
                              ? "bg-rose-50 text-rose-700"
                              : "bg-amber-50 text-amber-700"
                        }`}
                      >
                        {j.status}
                      </span>
                    </td>
                    <td className="tabular-nums py-2.5 pr-4">{j.attempts}</td>
                    <td className="tabular-nums py-2.5 pr-4 text-slate-500">
                      {formatDateTime(currentLocale(), j.created_at)}
                    </td>
                    <td className="py-2.5 text-rose-600">{j.error_message || "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      {installOpen && (
        <div
          ref={installDialogRef}
          tabIndex={-1}
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-950/50 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-labelledby="install-plugin-dialog-title"
        >
          <div className="max-h-[90vh] w-full max-w-2xl overflow-y-auto rounded-2xl bg-white p-6 shadow-2xl">
            <div className="flex items-start justify-between gap-2">
              <div>
                <h2
                  id="install-plugin-dialog-title"
                  className="text-lg font-extrabold tracking-tight text-navy-900"
                >
                  Install Platform or Compliance Plugin
                </h2>
                <p className="mt-1 text-xs text-slate-500">
                  Validated against frozen v1 JSON schemas and persisted on disk across restarts until removed manually.
                </p>
              </div>
              <button
                type="button"
                onClick={() => setInstallOpen(false)}
                className="rounded-lg border border-slate-200 px-2.5 py-1 text-xs font-semibold text-slate-600 hover:bg-slate-50"
              >
                Close
              </button>
            </div>

            <div
              role="tablist"
              aria-label="Plugin installation methods"
              className="mt-4 inline-flex rounded-xl border border-slate-200 bg-slate-50 p-1"
            >
              <button
                ref={(el) => {
                  installTabRefs.current.archive = el;
                }}
                id="install-tab-archive"
                type="button"
                role="tab"
                aria-selected={installTab === "archive"}
                aria-controls="install-panel-archive"
                tabIndex={installTab === "archive" ? 0 : -1}
                onKeyDown={(e) => handleInstallTabKeyDown(e, "archive")}
                onClick={() => setInstallTab("archive")}
                className={`inline-flex items-center gap-1.5 rounded-lg px-3.5 py-1.5 text-xs font-bold transition ${
                  installTab === "archive" ? "bg-navy-600 text-white" : "text-slate-600"
                }`}
              >
                <Archive className="h-3.5 w-3.5" aria-hidden="true" />
                Package Archive (.tar.gz / .zip)
              </button>
              <button
                ref={(el) => {
                  installTabRefs.current.yaml = el;
                }}
                id="install-tab-yaml"
                type="button"
                role="tab"
                aria-selected={installTab === "yaml"}
                aria-controls="install-panel-yaml"
                tabIndex={installTab === "yaml" ? 0 : -1}
                onKeyDown={(e) => handleInstallTabKeyDown(e, "yaml")}
                onClick={() => setInstallTab("yaml")}
                className={`inline-flex items-center gap-1.5 rounded-lg px-3.5 py-1.5 text-xs font-bold transition ${
                  installTab === "yaml" ? "bg-navy-600 text-white" : "text-slate-600"
                }`}
              >
                <FileCode2 className="h-3.5 w-3.5" aria-hidden="true" />
                Declarative YAML Compliance Pack
              </button>
            </div>

            {installTab === "archive" ? (
              <form
                id="install-panel-archive"
                role="tabpanel"
                aria-labelledby="install-tab-archive"
                onSubmit={handleInstallArchive}
                className="mt-4 space-y-4"
              >
                <div className="rounded-xl border border-navy-100 bg-navy-50/50 p-3.5 text-xs text-navy-900">
                  Upload any compiled <strong>Platform</strong> (<code className="font-mono font-semibold">dist/plugin.js</code> or Rust binary) or{" "}
                  <strong>Compliance</strong> bundle built with{" "}
                  <code className="font-mono font-semibold">@sampati/sdk</code> /{" "}
                  <code className="font-mono font-semibold">sampati-sdk</code> containing{" "}
                  <code className="font-mono">manifest.yaml</code>.
                </div>

                <div>
                  <label htmlFor="plugin-archive" className="block text-xs font-bold text-navy-800">
                    Select plugin bundle (<code className="font-mono">.tar.gz</code>,{" "}
                    <code className="font-mono">.tgz</code>, or <code className="font-mono">.zip</code>, max 50 MB)
                  </label>
                  <input
                    ref={archiveInputRef}
                    id="plugin-archive"
                    type="file"
                    required
                    accept=".tar.gz,.tgz,.zip"
                    onChange={(e) => {
                      setArchiveFile(e.target.files?.[0] || null);
                      setArchiveTrustAck(false);
                    }}
                    className="mt-1.5 w-full rounded-xl border border-dashed border-navy-300 bg-navy-50/30 px-3.5 py-3 text-xs file:mr-3 file:rounded-lg file:border-0 file:bg-navy-600 file:px-3 file:py-1.5 file:text-xs file:font-semibold file:text-white hover:file:bg-navy-700"
                  />
                </div>

                <label className="flex items-start gap-2 rounded-xl border border-amber-200 bg-amber-50/70 p-2.5 text-[11px] text-amber-900">
                  <input
                    type="checkbox"
                    checked={archiveTrustAck}
                    onChange={(e) => setArchiveTrustAck(e.target.checked)}
                    className="mt-0.5 h-3.5 w-3.5 rounded border-amber-300 text-navy-600"
                  />
                  <span>
                    I understand uploaded subprocess plugins run with the{" "}
                    <strong>same OS user privileges as the Sampati backend</strong> (no OS-level
                    sandbox) and should only be installed from trusted, reviewed sources.
                  </span>
                </label>

                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => setInstallOpen(false)}
                    className="rounded-xl border border-slate-300 px-4 py-2 text-xs font-semibold text-slate-700"
                  >
                    Cancel
                  </button>
                  <button
                    type="submit"
                    disabled={!archiveFile || !archiveTrustAck || busyId === "install"}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white hover:bg-navy-700 disabled:opacity-60"
                  >
                    <Upload className="h-3.5 w-3.5" aria-hidden="true" />
                    {busyId === "install" ? "Validating & Installing..." : "Install Plugin Package"}
                  </button>
                </div>
              </form>
            ) : (
              <form
                id="install-panel-yaml"
                role="tabpanel"
                aria-labelledby="install-tab-yaml"
                onSubmit={handleInstallYaml}
                className="mt-4 space-y-3.5"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-xs text-slate-600">
                    Load files or paste <code className="font-mono">manifest.yaml</code> and{" "}
                    <code className="font-mono">controls.yaml</code> for your declarative YAML compliance pack.
                  </span>
                  <div className="flex flex-wrap gap-2">
                    <label className="cursor-pointer rounded-lg border border-slate-300 bg-white px-2.5 py-1 text-[11px] font-semibold text-navy-700 hover:bg-slate-50 focus-within:outline focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-navy-600">
                      Load manifest.yaml
                      <input
                        type="file"
                        accept=".yaml,.yml"
                        className="sr-only"
                        onChange={async (e) => {
                          const f = e.target.files?.[0];
                          if (f) setManifestYaml(await f.text());
                        }}
                      />
                    </label>
                    <label className="cursor-pointer rounded-lg border border-slate-300 bg-white px-2.5 py-1 text-[11px] font-semibold text-navy-700 hover:bg-slate-50 focus-within:outline focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-navy-600">
                      Load controls.yaml
                      <input
                        type="file"
                        accept=".yaml,.yml"
                        className="sr-only"
                        onChange={async (e) => {
                          const f = e.target.files?.[0];
                          if (f) setControlsYaml(await f.text());
                        }}
                      />
                    </label>
                  </div>
                </div>

                <div>
                  <label htmlFor="yaml-manifest" className="block text-xs font-bold text-navy-800">
                    manifest.yaml
                  </label>
                  <textarea
                    id="yaml-manifest"
                    rows={6}
                    required
                    value={manifestYaml}
                    onChange={(e) => setManifestYaml(e.target.value)}
                    placeholder="schema_version: &quot;1.0.0&quot;..."
                    className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50 p-3 font-mono text-xs text-navy-900 focus:bg-white"
                  />
                </div>

                <div>
                  <label htmlFor="yaml-controls" className="block text-xs font-bold text-navy-800">
                    controls.yaml
                  </label>
                  <textarea
                    id="yaml-controls"
                    rows={8}
                    required
                    value={controlsYaml}
                    onChange={(e) => setControlsYaml(e.target.value)}
                    placeholder="controls: ..."
                    className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50 p-3 font-mono text-xs text-navy-900 focus:bg-white"
                  />
                </div>

                <label className="flex items-start gap-2 rounded-xl border border-amber-200 bg-amber-50/70 p-2.5 text-[11px] text-amber-900">
                  <input
                    type="checkbox"
                    checked={yamlTrustAck}
                    onChange={(e) => setYamlTrustAck(e.target.checked)}
                    className="mt-0.5 h-3.5 w-3.5 rounded border-amber-300 text-navy-600"
                  />
                  <span>
                    I understand uploaded compliance packs execute rule/subprocess definitions with
                    the <strong>same OS user privileges as the Sampati backend</strong> (no OS-level
                    sandbox) and are reviewed by me before installation.
                  </span>
                </label>

                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => setInstallOpen(false)}
                    className="rounded-xl border border-slate-300 px-4 py-2 text-xs font-semibold text-slate-700"
                  >
                    Cancel
                  </button>
                  <button
                    type="submit"
                    disabled={!yamlTrustAck || busyId === "install"}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white hover:bg-navy-700 disabled:opacity-60"
                  >
                    <Upload className="h-3.5 w-3.5" aria-hidden="true" />
                    {busyId === "install" ? "Validating..." : "Install YAML Pack"}
                  </button>
                </div>
              </form>
            )}
          </div>
        </div>
      )}

      {detailTarget && (() => {
        const dPub = derivePublisherStatus(detailTarget.listing, detailTarget.versionEntry);
        const dBadges = deriveQualityBadges(detailTarget.listing, detailTarget.versionEntry);
        const dVer = detailTarget.versionEntry;
        const dReviewed = isReleaseReviewed(detailTarget.listing, dVer);
        const dRevoked = dVer?.verification.status === "revoked";
        const dInstalled = installedMeta[detailTarget.listing.plugin_id];
        const dSame = dInstalled && dVer && dInstalled.version === dVer.version;
        return (
          <div
            ref={detailDialogRef}
            tabIndex={-1}
            className="fixed inset-0 z-40 flex items-center justify-center bg-navy-950/50 p-4 backdrop-blur-sm"
            role="dialog"
            aria-modal="true"
            aria-labelledby="marketplace-detail-dialog-title"
          >
            <div className="max-h-[90vh] w-full max-w-xl space-y-4 overflow-y-auto rounded-2xl bg-white p-6 shadow-2xl">
              <div className="flex items-start justify-between gap-2">
                <div>
                  <h2
                    id="marketplace-detail-dialog-title"
                    className="text-lg font-extrabold tracking-tight text-navy-900"
                  >
                    {detailTarget.listing.name}
                  </h2>
                  <p className="mt-0.5 font-mono text-[11px] text-slate-500">
                    {detailTarget.listing.plugin_id} · {detailTarget.listing.license} ·{" "}
                    {dPub.url ? (
                      <a
                        href={dPub.url}
                        target="_blank"
                        rel="noreferrer"
                        className="font-semibold text-navy-700 hover:underline"
                      >
                        {detailTarget.listing.author.name}
                      </a>
                    ) : (
                      detailTarget.listing.author.name
                    )}
                    {dPub.label ? ` (${dPub.label})` : ""}
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => setDetailTarget(null)}
                  className="rounded-lg border border-slate-200 px-2.5 py-1 text-xs font-semibold text-slate-600 hover:bg-slate-50"
                >
                  Close
                </button>
              </div>
              <p className="text-xs leading-relaxed text-slate-600">{dPub.criteria}</p>
              <p className="text-xs leading-relaxed text-slate-700">
                {detailTarget.listing.description}
              </p>
              <div className="space-y-2 rounded-xl border border-slate-200 bg-slate-50 p-3">
                <div className="text-xs font-bold text-navy-900">Quality badge criteria</div>
                <ul className="space-y-1.5 text-[11px] text-slate-600">
                  {dBadges.map((badge) => (
                    <li key={badge.id} className="flex flex-wrap items-start gap-2">
                      <span
                        className={`inline-flex rounded-full border px-2 py-0.5 text-[10px] font-semibold ${badgeClass(badge.tone)}`}
                      >
                        {badge.label}
                      </span>
                      <span className="flex-1">{badge.criteria}</span>
                    </li>
                  ))}
                </ul>
              </div>
              {dVer && (
                <div className="space-y-1.5 rounded-xl border border-slate-200 bg-white p-3 font-mono text-[11px] text-slate-600">
                  <div>Version: {dVer.version}</div>
                  <div className="break-all">Commit: {dVer.commit_sha}</div>
                  <div className="break-all">Artifact SHA-256: {dVer.artifact_sha256}</div>
                  <div className="break-all">Manifest SHA-256: {dVer.manifest_sha256}</div>
                </div>
              )}
              {detailTarget.listing.permissions.length > 0 && (
                <div className="rounded-xl border border-slate-200 bg-slate-50 p-3 text-xs">
                  <div className="font-bold text-navy-800">Declared permissions</div>
                  <ul className="mt-1.5 space-y-1 text-slate-600">
                    {detailTarget.listing.permissions.map((perm) => (
                      <li key={perm.scope}>
                        <code className="font-mono font-semibold text-navy-700">{perm.scope}</code> —{" "}
                        {perm.reason}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              <div className="flex justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setDetailTarget(null)}
                  className="rounded-xl border border-slate-300 px-4 py-2 text-xs font-semibold text-slate-700"
                >
                  Close
                </button>
                {hasRole("admin") && dVer && !dRevoked && (
                  <button
                    type="button"
                    disabled={Boolean(dSame) || busyId === `mkt:${detailTarget.listing.plugin_id}`}
                    onClick={() => handleInstallFromMarketplace(detailTarget.listing, dVer.version)}
                    className={`rounded-xl px-4 py-2 text-xs font-semibold transition disabled:opacity-50 ${
                      dReviewed
                        ? "bg-navy-600 text-white hover:bg-navy-700"
                        : "bg-amber-700 text-white hover:bg-amber-800"
                    }`}
                  >
                    {dSame ? `Installed v${dVer.version}` : `Install v${dVer.version}`}
                  </button>
                )}
              </div>
            </div>
          </div>
        );
      })()}

      {unverifiedTarget && (() => {
        const wReviewed = isReleaseReviewed(unverifiedTarget.listing, unverifiedTarget.versionEntry);
        const wBadges = deriveQualityBadges(unverifiedTarget.listing, unverifiedTarget.versionEntry);
        return (
        <div
          ref={unverifiedDialogRef}
          tabIndex={-1}
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-950/50 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-labelledby="unverified-plugin-dialog-title"
        >
          <div className="max-h-[90vh] w-full max-w-lg space-y-4 overflow-y-auto rounded-2xl border border-amber-300 bg-white p-6 shadow-2xl">
            <div className="flex items-start gap-3">
              <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-amber-100 text-amber-700">
                <AlertTriangle className="h-5 w-5" aria-hidden="true" />
              </div>
              <div>
                <h2
                  id="unverified-plugin-dialog-title"
                  className="text-lg font-extrabold tracking-tight text-navy-900"
                >
                  {wReviewed ? "Install Unsigned Plugin?" : "Install Unreviewed & Unsigned Plugin?"}
                </h2>
                <p className="mt-1 text-xs leading-relaxed text-slate-600">
                  <strong>{unverifiedTarget.listing.name}</strong> (
                  <code className="font-mono">
                    {unverifiedTarget.listing.plugin_id} v{unverifiedTarget.versionEntry.version}
                  </code>
                  ){" "}
                  {wReviewed
                    ? "is a maintainer-reviewed release, but it is unsigned because registry v1 has no cryptographic signature metadata yet."
                    : "is an unreviewed and unsigned community submission awaiting complete Sampati maintainer review (registry v1 has no cryptographic signature metadata yet)."}
                </p>
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {wBadges.map((badge) => (
                    <span
                      key={badge.id}
                      title={badge.criteria}
                      aria-label={`${badge.label}: ${badge.criteria}`}
                      className={`inline-flex rounded-full border px-2 py-0.5 text-[10px] font-semibold ${badgeClass(badge.tone)}`}
                    >
                      {badge.label}
                    </span>
                  ))}
                </div>
              </div>
            </div>

            <div className="space-y-1.5 rounded-xl border border-amber-200 bg-amber-50/70 p-3.5 text-xs text-amber-950">
              <div>
                <strong>Pinned Git Commit:</strong>{" "}
                <code className="font-mono">{unverifiedTarget.versionEntry.commit_sha}</code>
              </div>
              <div className="break-all">
                <strong>Artifact SHA-256:</strong>{" "}
                <code className="font-mono">{unverifiedTarget.versionEntry.artifact_sha256}</code>
              </div>
              <div>
                <a
                  href={`${unverifiedTarget.listing.repository.replace(/\/$/, "")}/tree/${unverifiedTarget.versionEntry.commit_sha}`}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1 font-semibold text-navy-800 underline"
                >
                  Inspect exact source code on author repository
                  <ExternalLink className="h-3 w-3" aria-hidden="true" />
                </a>
              </div>
            </div>

            {unverifiedTarget.listing.permissions.length > 0 && (
              <div className="rounded-xl border border-slate-200 bg-slate-50 p-3 text-xs">
                <div className="font-bold text-navy-800">Declared permissions</div>
                <ul className="mt-1.5 space-y-1 text-slate-600">
                  {unverifiedTarget.listing.permissions.map((perm) => (
                    <li key={perm.scope}>
                      <code className="font-mono font-semibold text-navy-700">{perm.scope}</code> —{" "}
                      {perm.reason}
                    </li>
                  ))}
                </ul>
              </div>
            )}

            <label className="flex items-start gap-2.5 text-xs leading-relaxed text-slate-700">
              <input
                type="checkbox"
                checked={unverifiedAccepted}
                onChange={(e) => setUnverifiedAccepted(e.target.checked)}
                className="mt-0.5 h-4 w-4 rounded border-slate-300 text-navy-600"
              />
              <span>
                {wReviewed ? (
                  <>
                    I understand this plugin release is <strong>unsigned</strong> (no cryptographic signature metadata in registry v1) and subprocess plugins execute with the <strong>same OS user privileges as the Sampati backend (no OS-level sandbox)</strong>.
                  </>
                ) : (
                  <>
                    I understand this unreviewed, unsigned community plugin is provided <strong>AS-IS</strong> without Sampati maintainer review or warranty. Subprocess plugins execute with the <strong>same OS user privileges as the Sampati backend (no OS-level sandbox)</strong>, and I accept full responsibility for running it in my workspace.
                  </>
                )}
              </span>
            </label>

            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  setUnverifiedTarget(null);
                  setUnverifiedAccepted(false);
                }}
                className="rounded-xl border border-slate-300 px-4 py-2 text-xs font-semibold text-slate-700"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={!unverifiedAccepted || busyId === `mkt:${unverifiedTarget.listing.plugin_id}`}
                onClick={() =>
                  handleInstallFromMarketplace(
                    unverifiedTarget.listing,
                    unverifiedTarget.versionEntry.version,
                    true
                  )
                }
                className="rounded-xl bg-amber-700 px-4 py-2 text-xs font-semibold text-white hover:bg-amber-800 disabled:opacity-50"
              >
                {wReviewed ? "Install Unsigned Plugin" : "Install Unreviewed Plugin"}
              </button>
            </div>
          </div>
        </div>
        );
      })()}

      {editingInstance && catalogById[editingInstance.plugin_id] && (
        <div
          ref={editInstanceDialogRef}
          tabIndex={-1}
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-950/50 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-labelledby="edit-instance-dialog-title"
        >
          <div className="max-h-[90vh] w-full max-w-lg overflow-y-auto rounded-2xl bg-white p-6 shadow-2xl">
            <h2
              id="edit-instance-dialog-title"
              className="text-lg font-extrabold tracking-tight text-navy-900"
            >
              Configure {editingInstance.display_name}
            </h2>
            <p className="mt-1 text-xs text-slate-500">
              Update non-secret configuration and UTC collection cadence. Secrets remain encrypted separately via Rotate secret.
            </p>
            <div className="mt-4">
              <SchemaConfigForm
                manifest={catalogById[editingInstance.plugin_id]}
                mode="edit"
                initialDisplayName={editingInstance.display_name}
                initialConfig={editingInstance.config}
                initialScheduleCron={editingInstance.schedule_cron}
                submitting={busyId === editingInstance.id}
                onCancel={() => setEditingInstance(null)}
                onSubmit={handleEditInstance}
              />
            </div>
          </div>
        </div>
      )}

      {uninstalling && (
        <div
          ref={uninstallDialogRef}
          tabIndex={-1}
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-950/50 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-labelledby="uninstall-plugin-dialog-title"
        >
          <div className="w-full max-w-md space-y-4 rounded-2xl bg-white p-6 shadow-2xl">
            <h2
              id="uninstall-plugin-dialog-title"
              className="text-lg font-extrabold tracking-tight text-navy-900"
            >
              Remove plugin &ldquo;{uninstalling.name}&rdquo;?
            </h2>
            <p className="text-xs leading-relaxed text-slate-600">
              This permanently removes <code className="font-mono">{uninstalling.id}</code> from persistent disk storage (and removes any configured connections, secrets, or controls owned by it). Historical immutable evidence records remain intact in the ledger.
            </p>
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setUninstalling(null)}
                className="rounded-xl border border-slate-300 px-4 py-2 text-xs font-semibold text-slate-700"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={busyId === `cat:${uninstalling.id}`}
                onClick={handleConfirmUninstall}
                className="rounded-xl bg-rose-600 px-4 py-2 text-xs font-semibold text-white hover:bg-rose-700 disabled:opacity-60"
              >
                Remove permanently
              </button>
            </div>
          </div>
        </div>
      )}

      {connecting && (
        <div
          ref={connectDialogRef}
          tabIndex={-1}
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-950/50 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-labelledby="connect-plugin-dialog-title"
        >
          <div className="max-h-[90vh] w-full max-w-lg overflow-y-auto rounded-2xl bg-white p-6 shadow-2xl">
            <h2
              id="connect-plugin-dialog-title"
              className="text-lg font-extrabold tracking-tight text-navy-900"
            >
              Connect {connecting.name}
            </h2>
            <p className="mt-1 text-xs text-slate-500">{t("plugins.readOnlyNote")}</p>
            <div className="mt-4">
              <SchemaConfigForm
                manifest={connecting}
                submitting={busyId === "connect"}
                onCancel={() => setConnecting(null)}
                onSubmit={handleConnect}
              />
            </div>
          </div>
        </div>
      )}

      {rotating && (
        <div
          ref={rotateDialogRef}
          tabIndex={-1}
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-950/50 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-labelledby="rotate-secret-dialog-title"
        >
          <form
            onSubmit={handleRotateSubmit}
            className="w-full max-w-md space-y-4 rounded-2xl bg-white p-6 shadow-2xl"
          >
            <h2
              id="rotate-secret-dialog-title"
              className="text-lg font-extrabold tracking-tight text-navy-900"
            >
              Rotate secret: {rotating.display_name}
            </h2>
            <div>
              <label htmlFor="rot-field" className="block text-xs font-bold text-navy-800">
                Secret field
              </label>
              <select
                id="rot-field"
                value={rotateField}
                onChange={(e) => setRotateField(e.target.value)}
                className="mt-1 w-full rounded-xl border border-slate-300 bg-white px-3.5 py-2 text-sm"
              >
                {rotating.configured_secret_fields.map((f) => (
                  <option key={f} value={f}>
                    {f}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label htmlFor="rot-val" className="block text-xs font-bold text-navy-800">
                New secret value
              </label>
              <input
                id="rot-val"
                type="password"
                required
                value={rotateValue}
                onChange={(e) => setRotateValue(e.target.value)}
                className="mt-1 w-full rounded-xl border border-slate-300 px-3.5 py-2 text-sm"
              />
            </div>
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  setRotating(null);
                  setRotateValue("");
                }}
                className="rounded-xl border border-slate-300 px-4 py-2 text-sm font-medium text-slate-700"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={busyId === rotating.id}
                className="rounded-xl bg-navy-600 px-4 py-2 text-sm font-semibold text-white hover:bg-navy-700"
              >
                Rotate &amp; encrypt
              </button>
            </div>
          </form>
        </div>
      )}
    </AppShell>
  );
}

export default function PluginsPage() {
  return (
    <Suspense
      fallback={
        <AppShell>
          <div className="h-24 animate-pulse rounded-2xl bg-white" />
        </AppShell>
      }
    >
      <PluginsPageInner />
    </Suspense>
  );
}
