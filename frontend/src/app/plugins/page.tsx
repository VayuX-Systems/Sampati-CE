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
} from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { ArchiveInstallSection, YamlInstallSection } from "./install-sections";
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
  if (tone === "verified") return "border-success-line bg-success-soft text-success-strong";
  if (tone === "danger") return "border-danger-line bg-danger-soft text-danger-strong";
  if (tone === "warning") return "border-warning-line bg-warning-soft text-warning-strong";
  return "border-line bg-surface-muted text-primary";
}

function PluginsPageInner() {
  const searchParams = useSearchParams();
  const { hasRole } = useAuth();
  const [catalog, setCatalog] = useState<PluginManifest[]>([]);
  const [installedMeta, setInstalledMeta] = useState<Record<string, InstalledPluginRecord>>({});
  const [loadErrors, setLoadErrors] = useState<Array<Record<string, string>>>([]);
  const [instances, setInstances] = useState<PluginInstance[]>([]);
  const [jobs, setJobs] = useState<JobRun[]>([]);
  const [activeTab, setActiveTab] = useState<"platform" | "compliance">(
    searchParams.get("tab") === "compliance" ? "compliance" : "platform"
  );
  const catalogFilter = activeTab;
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
      setError(err instanceof Error ? err.message : t("plugins.loadFailed"));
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
        fetch_error: err instanceof Error ? err.message : t("plugins.marketplaceLoadFailed"),
      });
    } finally {
      setMktLoading(false);
    }
  };

  useEffect(() => {
    load();
    loadMarketplace();
    if (window.location.hash === "#marketplace") {
      requestAnimationFrame(() =>
        document.getElementById("marketplace")?.scrollIntoView({ behavior: "smooth" })
      );
    }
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
        t("plugins.marketplaceInstalledNotice").replace(/\{(reviewLabel|name|version|commit)\}/g, (_, name: string) => {
          const values: Record<string, string> = {
            reviewLabel: String(warning.isReviewed
            ? t("plugins.installedReviewedPrefix")
            : t("plugins.installedUnreviewedPrefix")),
            name: String(res.installed.name),
            version: String(res.installed.version),
            commit: String(shortSha ? ` (@${shortSha})` : ""),
          };
          return values[name];
        })
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.marketplaceInstallFailed"));
    } finally {
      setBusyId(null);
    }
  };

  const handleInstallArchive = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!archiveFile) return;
    if (!archiveTrustAck) {
      setError(t("plugins.archiveTrustRequired"));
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
        t("plugins.archiveInstalledNotice").replace(/\{(type|name|id)\}/g, (_, name: string) => {
          const values: Record<string, string> = {
            type: String(res.installed.plugin_type),
            name: String(res.installed.name),
            id: String(res.installed.plugin_id),
          };
          return values[name];
        })
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.archiveInstallFailed"));
    } finally {
      setBusyId(null);
    }
  };

  const handleInstallYaml = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!yamlTrustAck) {
      setError(t("plugins.yamlTrustRequired"));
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
        t("plugins.yamlInstalledNotice").replace(/\{(name|count)\}/g, (_, name: string) => {
          const values: Record<string, string> = {
            name: String(res.installed.name),
            count: String(res.installed.control_count),
          };
          return values[name];
        })
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.yamlInstallFailed"));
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
          ? t("plugins.enabledNotice").replace(/\{(name|count)\}/g, (_, name: string) => {
            const values: Record<string, string> = {
              name: String(p.name),
              count: String(res.synced_controls),
            };
            return values[name];
          })
          : t("plugins.disabledNotice").replace(/\{(name|count)\}/g, (_, name: string) => {
            const values: Record<string, string> = {
              name: String(p.name),
              count: String(res.pruned_controls),
            };
            return values[name];
          })
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.updateStateFailed"));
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
        t("plugins.removedNotice").replace(/\{(name|count|pruned)\}/g, (_, name: string) => {
          const values: Record<string, string> = {
            name: String(target.name),
            count: String(res.uninstalled),
            pruned: String(res.pruned_controls),
          };
          return values[name];
        })
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.uninstallFailed"));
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
      setMessage(t("plugins.connectedNotice").replace("{name}", () => String(connecting.name)));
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
        setMessage(t("plugins.healthOkNotice").replace("{message}", () => String(res.message)));
      } else {
        setError(t("plugins.healthFailedNotice").replace("{message}", () => String(res.message)));
      }
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.healthTestFailed"));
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
        setError(t("plugins.collectionJobFailed"));
      } else if (mode === "queue") {
        setMessage(t("plugins.jobQueuedNotice").replace("{id}", () => String(res.job_run_id.slice(0, 8))));
      } else {
        setMessage(t("plugins.collectionNotice").replace("{status}", () => String(res.status)));
      }
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.collectionFailed"));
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
      setMessage(t("plugins.configurationUpdatedNotice").replace("{name}", () => String(payload.display_name)));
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
      setMessage(t("plugins.connectionStateNotice").replace(/\{(name|state)\}/g, (_, name: string) => {
        const values: Record<string, string> = {
          name: String(inst.display_name),
          state: String(inst.enabled ? t("plugins.disabledWord") : t("plugins.enabledWord")),
        };
        return values[name];
      }));
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.toggleFailed"));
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
      setMessage(t("plugins.secretRotatedNotice").replace(/\{(field|name)\}/g, (_, name: string) => {
        const values: Record<string, string> = {
          field: String(rotateField),
          name: String(rotating.display_name),
        };
        return values[name];
      }));
      setRotating(null);
      setRotateValue("");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.secretRotationFailed"));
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
        t("plugins.reconciledNotice").replace(/\{(active|pruned)\}/g, (_, name: string) => {
          const values: Record<string, string> = {
            active: String(res.synced_controls),
            pruned: String(res.pruned_controls),
          };
          return values[name];
        })
      );
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.syncFailed"));
    } finally {
      setBusyId(null);
    }
  };

  const handleDelete = async (id: string) => {
    setBusyId(id);
    setError(null);
    try {
      await api.deletePluginInstance(id);
      setMessage(t("plugins.connectionRemoved"));
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("plugins.deleteFailed"));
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
    (p) => p.plugin_type === catalogFilter
  );

  const visibleMarketplace = (marketplace?.plugins ?? []).filter((item) => {
    const activeVer = pickMarketplaceVersion(item);
    const isReviewed = isReleaseReviewed(item, activeVer ?? null);
    const isRevoked = activeVer?.verification.status === "revoked";
    if (item.plugin_type !== activeTab) return false;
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
          <h1 className="text-2xl font-extrabold tracking-tight text-primary">
            {t("plugins.title")}
          </h1>
          <p className="mt-1 text-sm text-muted">{t("plugins.subtitle")}</p>
        </div>
        {hasRole("admin") && (
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              disabled={busyId === "sync"}
              onClick={handleSyncPlugins}
              className="inline-flex items-center gap-2 rounded-xl border border-line bg-card px-3.5 py-2 text-xs font-semibold text-primary shadow-2xs transition hover:bg-surface-muted disabled:opacity-60"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${busyId === "sync" ? "animate-spin" : ""}`}
                aria-hidden="true"
              />
              {t("plugins.syncAndPrune")}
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
              className="inline-flex items-center gap-2 rounded-xl bg-action px-4 py-2 text-xs font-semibold text-action-text shadow-sm transition hover:bg-action-hover"
            >
              <Plus className="h-4 w-4 text-saffron-300" aria-hidden="true" />
              {t("plugins.installPlugin")}
            </button>
          </div>
        )}
      </div>

      <div className="mt-6 flex gap-2" role="tablist" aria-label={t("plugins.typeLabel")}>
        {([["platform", t("plugins.platformTab"), t("plugins.platformTabHint")], ["compliance", t("plugins.complianceTab"), t("plugins.complianceTabHint")]] as const).map(([id, label, hint]) => (
          <button key={id} type="button" role="tab" aria-selected={activeTab === id} onClick={() => setActiveTab(id)} className={`rounded-2xl border px-4 py-3 text-left transition ${activeTab === id ? "border-action bg-action text-action-text" : "border-line bg-card text-primary hover:border-line"}`}>
            <span className="block text-sm font-bold">{label}</span>
            <span className={`block text-xs ${activeTab === id ? "text-navy-100" : "text-muted"}`}>{hint}</span>
          </button>
        ))}
      </div>

      {loadErrors.length > 0 && (
        <div
          role="alert"
          className="mt-4 rounded-xl border border-warning-line bg-warning-soft px-4 py-3 text-xs text-warning-strong"
        >
          <strong>{t("plugins.loadErrorsLabel")}</strong>{" "}
          {loadErrors.map((le) => `${le.plugin || le.name || t("plugins.unknownPlugin")}: ${le.error}`).join(" | ")}
        </div>
      )}

      {revokedInstalled.length > 0 && (
        <div
          role="alert"
          className="mt-4 flex items-start gap-2.5 rounded-xl border border-danger-line bg-danger-soft px-4 py-3 text-xs text-danger-strong"
        >
          <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-danger-strong" aria-hidden="true" />
          <div>
            <strong>{t("plugins.revokedAdvisoryTitle")}</strong>{" "}
            {revokedInstalled
              .map((r) => `${r.name} (${r.plugin_id} v${r.version})`)
              .join(", ")}{" "}
            {t("plugins.revokedAdvisoryBody")}
          </div>
        </div>
      )}

      {message && (
        <div
          role="status"
          className="mt-4 flex items-center gap-2 rounded-xl border border-success-line bg-success-soft px-4 py-3 text-sm font-medium text-success-strong"
        >
          <CheckCircle2 className="h-4 w-4 shrink-0 text-success-strong" aria-hidden="true" />
          <span>{message}</span>
        </div>
      )}
      {error && (
        <div
          role="alert"
          className="mt-4 rounded-xl border border-danger-line bg-danger-soft px-4 py-3 text-sm text-danger-strong"
        >
          {error}
        </div>
      )}

      <section className="mt-6">
        <div className="flex items-center gap-2">
          <h2 className="text-base font-bold tracking-tight text-primary">
            {t("plugins.instancesHeading")}
          </h2>
          <span className="tabular-nums rounded-full bg-surface-strong px-2 py-0.5 text-[11px] font-bold text-primary">
            {instances.length}
          </span>
        </div>

        {instances.length === 0 ? (
          <div className="mt-3 flex flex-col items-center rounded-2xl border border-dashed border-line-strong bg-card p-8 text-center shadow-card">
            <PlugZap className="h-8 w-8 text-faint" aria-hidden="true" />
            <p className="mt-2 max-w-md text-sm text-muted">
              {t("plugins.noConnections")}
            </p>
          </div>
        ) : (
          <div className="mt-3 grid gap-4 md:grid-cols-2">
            {instances.map((inst) => (
              <div
                key={inst.id}
                className={`rounded-2xl border border-line bg-card p-5 shadow-card transition hover:shadow-card-hover ${
                  inst.enabled ? "" : "opacity-75"
                }`}
              >
                <div className="flex items-start justify-between gap-2">
                  <div>
                    <h3 className="flex items-center gap-2 font-bold text-primary">
                      <span>{inst.display_name}</span>
                      {!inst.enabled && (
                        <span className="rounded bg-surface-strong px-1.5 py-0.5 text-[10px] font-bold uppercase text-muted">
                          {t("plugins.paused")}
                        </span>
                      )}
                    </h3>
                    <div className="mt-0.5 font-mono text-xs text-muted">
                      {inst.plugin_id} v{inst.plugin_version}
                    </div>
                  </div>
                  <span
                    className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-semibold capitalize ${
                      inst.status === "healthy"
                        ? "border-emerald-500/30 bg-emerald-500/10 text-success-strong"
                        : inst.status === "partial" || inst.status === "degraded"
                          ? "border-amber-500/30 bg-amber-500/10 text-warning-strong"
                          : inst.status === "error"
                            ? "border-rose-500/30 bg-rose-500/10 text-danger-strong"
                            : "border-line-strong bg-surface-muted text-primary"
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
                  <p className="mt-2.5 rounded-xl border border-danger-line bg-danger-soft px-3 py-2 text-xs text-danger-strong">
                    {inst.last_error}
                  </p>
                )}

                <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted">
                  <span className="inline-flex items-center gap-1">
                    <Lock className="h-3 w-3 text-success-strong" aria-hidden="true" />
                    {t("plugins.encryptedSecretsLabel")}{" "}
                    <strong className="font-mono text-primary">
                      {inst.configured_secret_fields.join(", ") || t("plugins.noSecrets")}
                    </strong>
                  </span>
                  <span>·</span>
                  <span className="tabular-nums">
                    {t("plugins.lastCollectedLabel")}{" "}
                    {inst.last_collected_at
                      ? formatDateTime(currentLocale(), inst.last_collected_at)
                      : t("plugins.neverCollected")}
                  </span>
                </div>

                {hasRole("editor") && (
                  <div className="mt-4 flex flex-wrap items-center gap-2 border-t border-line pt-3.5">
                    <button
                      type="button"
                      disabled={busyId === inst.id}
                      onClick={() => handleTest(inst.id)}
                      className="inline-flex items-center gap-1.5 rounded-xl border border-line-strong bg-card px-3 py-1.5 text-xs font-semibold text-primary transition hover:bg-surface-muted disabled:opacity-60"
                    >
                      <Activity className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                      {t("plugins.testHealth")}
                    </button>
                    <button
                      type="button"
                      disabled={busyId === inst.id}
                      onClick={() => handleCollect(inst.id, "sync")}
                      className="inline-flex items-center gap-1.5 rounded-xl bg-action px-3 py-1.5 text-xs font-semibold text-action-text shadow-2xs transition hover:bg-action-hover disabled:opacity-60"
                    >
                      <Play className="h-3.5 w-3.5 text-saffron-300" aria-hidden="true" />
                      {t("plugins.collectNow")}
                    </button>
                    <button
                      type="button"
                      disabled={busyId === inst.id}
                      onClick={() => handleCollect(inst.id, "queue")}
                      aria-label={t("plugins.queueJobLabel").replace("{name}", () => String(inst.display_name))}
                      title={t("plugins.queueJobHint")}
                      className="inline-flex items-center gap-1 rounded-xl border border-line bg-surface-muted px-2.5 py-1.5 text-xs font-semibold text-primary transition hover:bg-surface-strong disabled:opacity-60"
                    >
                      <Clock className="h-3.5 w-3.5" aria-hidden="true" />
                      {t("plugins.queue")}
                    </button>
                    {hasRole("admin") && (
                      <>
                        {catalogById[inst.plugin_id] && (
                          <button
                            type="button"
                            disabled={busyId === inst.id}
                            onClick={() => setEditingInstance(inst)}
                            className="inline-flex items-center gap-1 rounded-xl border border-line-strong bg-card px-2.5 py-1.5 text-xs font-semibold text-primary transition hover:bg-surface-muted"
                          >
                            <Settings2 className="h-3.5 w-3.5" aria-hidden="true" />
                            {t("plugins.configure")}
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
                            className="inline-flex items-center gap-1 rounded-xl border border-accent-line bg-accent-soft px-2.5 py-1.5 text-xs font-semibold text-accent-strong transition hover:bg-accent-soft"
                          >
                            <KeyRound className="h-3.5 w-3.5" aria-hidden="true" />
                            {t("plugins.rotateSecret")}
                          </button>
                        )}
                        <button
                          type="button"
                          disabled={busyId === inst.id}
                          onClick={() => handleToggleEnabled(inst)}
                          aria-label={inst.enabled ? t("plugins.pauseLabel").replace("{name}", () => String(inst.display_name)) : t("plugins.resumeLabel").replace("{name}", () => String(inst.display_name))}
                          className="inline-flex items-center gap-1 rounded-xl border border-line-strong px-2.5 py-1.5 text-xs font-medium text-primary hover:bg-surface-muted"
                        >
                          <Power className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                        <button
                          type="button"
                          disabled={busyId === inst.id}
                          onClick={() => handleDelete(inst.id)}
                          aria-label={t("plugins.deleteLabel").replace("{name}", () => String(inst.display_name))}
                          className="ml-auto inline-flex items-center gap-1 rounded-xl border border-danger-line px-2.5 py-1.5 text-xs font-medium text-danger-strong hover:bg-danger-soft"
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
            <h2 className="text-base font-bold tracking-tight text-primary">
              {t("plugins.catalogHeading")}
            </h2>
            <span className="tabular-nums rounded-full bg-surface-strong px-2 py-0.5 text-[11px] font-bold text-primary">
              {visibleCatalog.length}
            </span>
          </div>

        </div>

        {visibleCatalog.length === 0 ? (
          <div className="mt-3 flex flex-col items-center rounded-2xl border border-dashed border-line-strong bg-card p-8 text-center text-sm text-muted shadow-card">
            <Archive className="h-8 w-8 text-faint" aria-hidden="true" />
            <p className="mt-2 max-w-md">
              {t("plugins.catalogEmptyPrefix")} {t(`plugins.marketplaceFilter.${catalogFilter}`)} {t("plugins.catalogEmptyAfterType")}{" "}
              <strong>{t("plugins.installPlugin")}</strong> {t("plugins.catalogEmptyUploadPrefix")} <code className="font-mono">.tar.gz</code>/
              <code className="font-mono">.zip</code> {t("plugins.catalogEmptyUploadSuffix")}
            </p>
            {hasRole("admin") && (
              <button
                type="button"
                onClick={() => setInstallOpen(true)}
                className="mt-4 inline-flex items-center gap-1.5 rounded-xl bg-action px-4 py-2 text-xs font-semibold text-action-text hover:bg-action-hover"
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                {t("plugins.installPlugin")}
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
                  className={`flex flex-col rounded-2xl border border-line bg-card p-5 shadow-card transition hover:border-line hover:shadow-card-hover ${
                    isEnabled ? "" : "opacity-75"
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div>
                      <h3 className="font-bold text-primary">{p.name}</h3>
                      <div className="mt-0.5 font-mono text-xs text-muted">
                        {p.id} · v{p.version} · {p.license}
                      </div>
                    </div>
                    <div className="flex flex-col items-end gap-1">
                      <span className="rounded-md bg-surface-muted px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-primary">
                        {p.plugin_type}
                      </span>
                      <span
                        className={`rounded-md px-2 py-0.5 text-[10px] font-bold uppercase ${
                          isEnabled
                            ? "bg-success-soft text-success-strong"
                            : "bg-surface-muted text-muted"
                        }`}
                      >
                        {isEnabled ? t("plugins.active") : t("settings.webhookDisabled")}
                      </span>
                    </div>
                  </div>
                  <p className="mt-2.5 flex-1 text-xs leading-relaxed text-muted">
                    {p.description}
                  </p>
                  <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-lg bg-surface-muted px-2.5 py-1.5 font-mono text-[11px] text-muted">
                    <span className="min-w-0 break-words leading-relaxed">
                      {p.plugin_type === "platform"
                        ? t("plugins.emitsLabel").replace("{types}", () => String(p.provides_evidence_types.join(", ")))
                        : t("plugins.frameworkLabel").replace(/\{(framework|version|controls)\}/g, (_, name: string) => {
                          const values: Record<string, string> = {
                            framework: String(p.framework),
                            version: String(p.framework_version),
                            controls: String(meta ? t("plugins.frameworkControlCount").replace("{count}", () => String(meta.control_count)) : ""),
                          };
                          return values[name];
                        })}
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
                                ? "bg-success-soft text-success-strong"
                                : installedReviewed === false
                                  ? "bg-warning-soft text-warning-strong"
                                  : "bg-surface-muted text-muted"
                              : "bg-card text-primary"
                          }`}
                        >
                          {isMkt ? (
                            installedReviewed === true ? (
                              <>
                                <ShieldCheck className="h-3 w-3" aria-hidden="true" />
                                {t("plugins.sourceReviewed")}
                                {meta.commit_sha ? ` @${meta.commit_sha.slice(0, 7)}` : ""}
                              </>
                            ) : installedReviewed === false ? (
                              <>
                                <AlertTriangle className="h-3 w-3" aria-hidden="true" />
                                {t("plugins.sourceUnreviewed")}
                                {meta.commit_sha ? ` @${meta.commit_sha.slice(0, 7)}` : ""}
                              </>
                            ) : (
                              <>
                                {t("plugins.sourceMarketplace")}
                                {meta.commit_sha ? ` @${meta.commit_sha.slice(0, 7)}` : ""}
                              </>
                            )
                          ) : meta.source === "ui_archive" ? (
                            t("plugins.sourceArchive")
                          ) : meta.source === "ui_yaml" ? (
                            t("plugins.sourceYaml")
                          ) : (
                            t("plugins.sourceDisk")
                          )}
                        </span>
                        );
                      })()}
                  </div>
                  {(meta?.source === "marketplace" || meta?.source === "marketplace_unverified") &&
                    mktById[p.id]?.latest_verified_version &&
                    mktById[p.id].latest_verified_version !== p.version &&
                    hasRole("admin") && (
                      <div className="mt-2.5 flex items-center justify-between gap-2 rounded-xl border border-accent-line bg-accent-soft px-3 py-2 text-xs text-accent-strong">
                        <span>
                          {t("plugins.reverifiedRelease")}{" "}
                          <strong className="font-mono">
                            v{mktById[p.id].latest_verified_version}
                          </strong>{" "}
                          {t("plugins.releaseAvailable")}
                        </span>
                        <button
                          type="button"
                          disabled={busyId === `mkt:${p.id}`}
                          onClick={() => handleInstallFromMarketplace(mktById[p.id])}
                          className="rounded-lg bg-action px-2.5 py-1 text-[11px] font-semibold text-action-text hover:bg-action-hover"
                        >
                          {busyId === `mkt:${p.id}`
                            ? t("plugins.verifying")
                            : t("plugins.updateVersionLabel").replace("{version}", () => String(mktById[p.id].latest_verified_version))}
                        </button>
                      </div>
                    )}

                  <div className="mt-4 flex flex-wrap items-center gap-2">
                    {p.plugin_type === "platform" && hasRole("admin") && (
                      <button
                        type="button"
                        disabled={!isEnabled}
                        onClick={() => setConnecting(p)}
                        className="rounded-xl bg-action px-4 py-2 text-xs font-semibold text-action-text shadow-2xs transition hover:bg-action-hover disabled:opacity-50"
                      >
                        {t("plugins.connect")}
                      </button>
                    )}
                    {p.plugin_type === "compliance" && p.framework && (
                      <Link
                        href={`/controls?framework=${encodeURIComponent(p.framework)}`}
                        className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-surface-muted px-3 py-1.5 text-xs font-semibold text-primary transition hover:bg-surface-strong"
                      >
                        <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" />
                        {t("plugins.viewControls")}
                      </Link>
                    )}
                    {hasRole("admin") && (
                      <>
                        <button
                          type="button"
                          disabled={busyId === `cat:${p.id}`}
                          onClick={() => handleToggleCatalogPlugin(p, !isEnabled)}
                          className="inline-flex items-center gap-1 rounded-xl border border-line-strong bg-card px-3 py-1.5 text-xs font-semibold text-primary transition hover:bg-surface-muted"
                        >
                          <Power className="h-3.5 w-3.5" aria-hidden="true" />
                          {isEnabled ? t("settings.disableWebhook") : t("plugins.enable")}
                        </button>
                        {(!meta || meta.removable) && (
                          <button
                            type="button"
                            disabled={busyId === `cat:${p.id}`}
                            onClick={() => setUninstalling(p)}
                            aria-label={t("plugins.uninstallLabel").replace("{name}", () => String(p.name))}
                            className="ml-auto inline-flex items-center gap-1 rounded-xl border border-danger-line px-2.5 py-1.5 text-xs font-semibold text-danger-strong transition hover:bg-danger-soft"
                          >
                            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                            {t("plugins.remove")}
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

      <section id="marketplace" className="mt-8 scroll-mt-24 rounded-2xl border border-line bg-card p-5 shadow-card">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <Store className="h-4 w-4 text-accent-strong" aria-hidden="true" />
              <h2 className="text-base font-bold tracking-tight text-primary">
                {t("plugins.marketplaceHeading")}
              </h2>
              <span className="inline-flex items-center gap-1 rounded-full bg-success-soft px-2.5 py-0.5 text-[11px] font-semibold text-success-strong">
                <ShieldCheck className="h-3 w-3" aria-hidden="true" />
                {t("plugins.pinnedReleaseLabel")}
              </span>
            </div>
            <p className="mt-1 text-xs text-muted">
              {t("plugins.marketplaceSubtitle")} {t("plugins.reverificationNote")}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative">
              <Search
                className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-muted"
                aria-hidden="true"
              />
              <input
                type="search"
                aria-label={t("plugins.marketplaceSearchLabel")}
                placeholder={t("plugins.marketplaceSearchPlaceholder")}
                value={mktSearch}
                onChange={(e) => setMktSearch(e.target.value)}
                className="w-48 rounded-xl border border-line bg-surface-muted py-1.5 pl-8 pr-3 text-xs text-primary focus:bg-card"
              />
            </div>
              <div
                role="group"
                aria-label={t("plugins.marketplaceFilterLabel")}
                className="inline-flex flex-wrap rounded-xl border border-line bg-surface-muted p-0.5"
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
                          ? "bg-action text-action-text"
                          : "text-muted hover:text-primary"
                      }`}
                    >
                      {t(`plugins.marketplaceFilter.${kind}`)}
                    </button>
                  )
                )}
              </div>
              <button
                type="button"
                disabled={mktLoading}
                onClick={loadMarketplace}
                className="inline-flex items-center gap-1.5 rounded-xl border border-line bg-card px-3 py-1.5 text-xs font-semibold text-primary hover:bg-surface-muted disabled:opacity-60"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${mktLoading ? "animate-spin" : ""}`}
                  aria-hidden="true"
                />
                {t("plugins.refresh")}
              </button>
            </div>
          </div>

          <div className="mt-3 rounded-xl border border-line bg-surface-muted px-3.5 py-2.5 text-[11px] leading-relaxed text-muted">
            <strong className="text-primary">{t("plugins.communityNoticeTitle")}</strong>{" "}
            {t("plugins.communityNoticeBody")}
          </div>

          <div className="mt-3 rounded-xl border border-success-line bg-success-soft px-3.5 py-2.5 text-[11px] leading-relaxed text-muted">
            <strong className="text-primary">{t("plugins.verifiedMeaningTitle")}</strong>{" "}
            {t("plugins.verifiedMeaningBody")}
          </div>

          {marketplace?.enabled === false ? (
            <div className="mt-4 rounded-xl border border-line bg-surface-muted px-4 py-3 text-xs text-muted">
              {t("plugins.marketplaceDisabledNote")} <strong>{t("plugins.installPlugin")}</strong>.
            </div>
          ) : marketplace?.fetch_error ? (
            <div className="mt-4 rounded-xl border border-warning-line bg-warning-soft px-4 py-3 text-xs text-warning-strong">
              {t("plugins.marketplaceUnavailablePrefix")}{marketplace.fetch_error}{t("plugins.marketplaceUnavailableSuffix")}
            </div>
          ) : visibleMarketplace.length === 0 ? (
            <div className="mt-4 flex flex-col items-center rounded-xl border border-dashed border-line bg-surface-muted p-7 text-center">
              <Store className="h-7 w-7 text-faint" aria-hidden="true" />
              <p className="mt-2 max-w-lg text-xs leading-relaxed text-muted">
                {mktSearch || mktFilter !== "all"
                  ? t("plugins.marketplaceNoMatches")
                  : t("plugins.marketplaceEmpty")}
              </p>
              <a
                href="https://github.com/VayuX-Systems/sampati-plugin-sdk/tree/main/marketplace"
                target="_blank"
                rel="noreferrer"
                className="mt-3 inline-flex items-center gap-1.5 rounded-lg border border-line bg-card px-3 py-1.5 text-xs font-semibold text-primary hover:bg-surface-muted"
              >
                {t("plugins.browseMarketplace")}
                <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
              </a>
            </div>
          ) : (
            <div className="mt-4 grid min-w-0 gap-4 md:grid-cols-2">
              {visibleMarketplace.map((item) => {
                const verEntry = pickMarketplaceVersion(item);
                const status = verEntry?.verification.status ?? "pending";
                const isReviewed = isReleaseReviewed(item, verEntry ?? null);
                const isRevoked = status === "revoked";
                const installed = installedMeta[item.plugin_id];
                const isSameInstalled = installed && verEntry && installed.version === verEntry.version;
                const publisher = derivePublisherStatus(item, verEntry ?? null, t);
                const badges = deriveQualityBadges(item, verEntry ?? null, t);
                return (
                  <div
                    key={item.plugin_id}
                    className={`flex min-w-0 flex-col overflow-hidden rounded-2xl border p-4 transition hover:bg-card ${
                      isRevoked
                        ? "border-danger-line bg-danger-soft"
                        : isReviewed
                          ? "border-line bg-surface-muted hover:border-line"
                          : "border-warning-line bg-warning-soft hover:border-warning-line"
                    }`}
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div>
                        <h3 className="text-sm font-bold text-primary">{item.name}</h3>
                        <div className="mt-0.5 flex flex-wrap items-center gap-1.5 font-mono text-[11px] text-muted">
                          <span>
                            {item.plugin_id} · {item.license} {t("plugins.authorPrefix")}{" "}
                            {publisher.url ? (
                              <a
                                href={publisher.url}
                                target="_blank"
                                rel="noreferrer"
                                className="font-semibold text-primary hover:underline"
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
                                  ? "border-success-line bg-success-soft text-success-strong"
                                  : "border-line bg-surface-muted text-muted"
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
                      <span className="rounded-md bg-surface-muted px-2 py-0.5 text-[10px] font-bold uppercase text-primary">
                        {item.plugin_type}
                      </span>
                    </div>
                    <div
                      className="mt-2.5 flex flex-wrap gap-1.5"
                      aria-label={t("plugins.qualityBadgesLabel")}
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
                    <p className="mt-2 min-w-0 flex-1 break-words text-xs leading-relaxed text-muted">
                      {item.description}
                    </p>
                    {!isReviewed && !isRevoked && (
                      <div className="mt-2.5 flex items-start gap-2 rounded-lg border border-warning-line/80 bg-warning-soft px-3 py-2 text-[11px] text-warning-strong">
                        <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-warning-strong" aria-hidden="true" />
                        <span>
                          <strong>{t("plugins.unreviewedWarningTitle")}</strong> {t("plugins.unreviewedWarningBody")}
                        </span>
                      </div>
                    )}
                    {isRevoked && (
                      <div className="mt-2.5 flex items-start gap-2 rounded-lg border border-danger-line bg-danger-soft px-3 py-2 text-[11px] text-danger-strong">
                        <ShieldAlert className="mt-0.5 h-3.5 w-3.5 shrink-0 text-danger-strong" aria-hidden="true" />
                        <span>
                          <strong>{t("plugins.revokedWarningTitle")}</strong> {t("plugins.revokedWarningBody")}
                        </span>
                      </div>
                    )}
                    {verEntry && (
                      <div className="mt-3 min-w-0 space-y-1 overflow-hidden rounded-lg border border-line bg-card px-3 py-2 font-mono text-[11px] text-muted">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          {isReviewed ? (
                            <span className="inline-flex items-center gap-1 font-semibold text-success-strong">
                              <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" />
                              {t("plugins.reviewedVersionPrefix")}{verEntry.version}
                            </span>
                          ) : isRevoked ? (
                            <span className="inline-flex items-center gap-1 font-semibold text-danger-strong">
                              <ShieldAlert className="h-3.5 w-3.5" aria-hidden="true" />
                              {t("plugins.revokedVersionPrefix")}{verEntry.version}
                            </span>
                          ) : (
                            <span className="inline-flex items-center gap-1 font-semibold text-warning-strong">
                              <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
                              {t("plugins.unreviewedVersionPrefix")}{verEntry.version}
                            </span>
                          )}
                          <span className="inline-flex items-center gap-1 text-muted">
                            <GitCommitHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
                            {verEntry.commit_sha.slice(0, 12)}
                          </span>
                        </div>
                        <div className="min-w-0 truncate text-[10px] text-muted">
                          SHA-256: {verEntry.artifact_sha256}
                        </div>
                      </div>
                    )}
                    {isReviewed && verEntry?.verification.reviewed_by && verEntry.verification.reviewed_at && (
                      <p className="mt-2 text-[11px] font-medium text-success-strong">
                        {t("plugins.reviewedByLine")
                          .replace("{reviewer}", () => String(verEntry.verification.reviewed_by))
                          .replace("{reviewedAt}", () => String(verEntry.verification.reviewed_at))
                          .replace("{version}", () => String(verEntry.version))}
                      </p>
                    )}
                    {installed &&
                      item.versions.some(
                        (v) => v.version === installed.version && v.verification.status === "revoked"
                      ) && (
                        <p className="mt-2 rounded-lg border border-danger-line bg-danger-soft px-3 py-2 text-[11px] font-medium text-danger-strong">
                          {t("plugins.revokedInstalledNote")}
                        </p>
                      )}
                    <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
                      <div className="flex flex-wrap items-center gap-3">
                        <button
                          type="button"
                          onClick={() => setDetailTarget({ listing: item, versionEntry: verEntry ?? null })}
                          className="text-xs font-semibold text-primary hover:underline"
                        >
                          {t("plugins.viewDetails")}
                        </button>
                        <a
                          href={
                            verEntry
                              ? `${item.repository.replace(/\/$/, "")}/tree/${verEntry.commit_sha}`
                              : item.repository
                          }
                          target="_blank"
                          rel="noreferrer"
                          className="inline-flex items-center gap-1 text-xs font-semibold text-primary hover:underline"
                        >
                          {t("plugins.inspectCommit")}
                          <ExternalLink className="h-3 w-3" aria-hidden="true" />
                        </a>
                      </div>
                      {hasRole("admin") && verEntry && !isRevoked && (
                        <button
                          type="button"
                          disabled={Boolean(isSameInstalled) || busyId === `mkt:${item.plugin_id}`}
                          onClick={() => handleInstallFromMarketplace(item, verEntry.version)}
                          className={`inline-flex items-center gap-1.5 rounded-xl px-3.5 py-1.5 text-xs font-semibold transition disabled:bg-surface-strong disabled:text-muted ${
                            isReviewed
                              ? "bg-action text-action-text hover:bg-action-hover"
                              : "border border-amber-400 bg-warning-soft text-warning-strong hover:bg-amber-200"
                          }`}
                        >
                          {isSameInstalled
                            ? t("plugins.installedVersionLabel").replace("{version}", () => String(verEntry.version))
                            : busyId === `mkt:${item.plugin_id}`
                              ? t("plugins.verifyingAndInstalling")
                              : !isReviewed
                                ? t("plugins.installUnreviewedVersionLabel").replace("{version}", () => String(verEntry.version))
                                : installed
                                  ? t("plugins.updateVersionLabel").replace("{version}", () => String(verEntry.version))
                                  : t("plugins.installVersionLabel").replace("{version}", () => String(verEntry.version))}
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
      </section>

      <section className="mt-8 rounded-2xl border border-line bg-card p-5 shadow-card">
        <h2 className="text-base font-bold tracking-tight text-primary">
          {t("plugins.jobsHeading")}
        </h2>
        {jobs.length === 0 ? (
          <p className="mt-2 text-xs text-muted">{t("plugins.noJobs")}</p>
        ) : (
          <div className="mt-3 overflow-x-auto">
            <table className="w-full text-left text-xs">
              <caption className="sr-only">{t("plugins.jobsCaption")}</caption>
              <thead className="border-b border-line text-[11px] font-bold uppercase tracking-wider text-muted">
                <tr>
                  <th scope="col" className="py-2.5 pr-4">{t("plugins.jobType")}</th>
                  <th scope="col" className="py-2.5 pr-4">{t("plugins.jobStatus")}</th>
                  <th scope="col" className="py-2.5 pr-4">{t("settings.attempts")}</th>
                  <th scope="col" className="py-2.5 pr-4">{t("plugins.jobCreated")}</th>
                  <th scope="col" className="py-2.5">{t("plugins.jobError")}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-line">
                {jobs.slice(0, 15).map((j) => (
                  <tr key={j.id}>
                    <td className="py-2.5 pr-4 font-mono font-semibold text-primary">
                      {j.job_type}
                    </td>
                    <td className="py-2.5 pr-4">
                      <span
                        className={`inline-flex rounded-full px-2 py-0.5 text-[11px] font-semibold capitalize ${
                          j.status === "succeeded"
                            ? "bg-success-soft text-success-strong"
                            : j.status === "failed"
                              ? "bg-danger-soft text-danger-strong"
                              : "bg-warning-soft text-warning-strong"
                        }`}
                      >
                        {j.status}
                      </span>
                    </td>
                    <td className="tabular-nums py-2.5 pr-4">{j.attempts}</td>
                    <td className="tabular-nums py-2.5 pr-4 text-muted">
                      {formatDateTime(currentLocale(), j.created_at)}
                    </td>
                    <td className="py-2.5 text-danger-strong">{j.error_message || "—"}</td>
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
          <div className="max-h-[90vh] w-full max-w-2xl overflow-y-auto rounded-2xl bg-card p-6 shadow-2xl">
            <div className="flex items-start justify-between gap-2">
              <div>
                <h2
                  id="install-plugin-dialog-title"
                  className="text-lg font-extrabold tracking-tight text-primary"
                >
                  {t("plugins.installDialogTitle")}
                </h2>
                <p className="mt-1 text-xs text-muted">
                  {t("plugins.installDialogHint")}
                </p>
              </div>
              <button
                type="button"
                onClick={() => setInstallOpen(false)}
                className="rounded-lg border border-line px-2.5 py-1 text-xs font-semibold text-muted hover:bg-surface-muted"
              >
                {t("plugins.close")}
              </button>
            </div>

            <div
              role="tablist"
              aria-label={t("plugins.installMethodsLabel")}
              className="mt-4 inline-flex rounded-xl border border-line bg-surface-muted p-1"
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
                  installTab === "archive" ? "bg-action text-action-text" : "text-muted"
                }`}
              >
                <Archive className="h-3.5 w-3.5" aria-hidden="true" />
                {t("plugins.archiveTab")}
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
                  installTab === "yaml" ? "bg-action text-action-text" : "text-muted"
                }`}
              >
                <FileCode2 className="h-3.5 w-3.5" aria-hidden="true" />
                {t("plugins.yamlTab")}
              </button>
            </div>

            {installTab === "archive" ? (
              <ArchiveInstallSection
                archiveFile={archiveFile}
                archiveTrustAck={archiveTrustAck}
                busy={busyId === "install"}
                archiveInputRef={archiveInputRef}
                onFileChange={(file) => {
                  setArchiveFile(file);
                  setArchiveTrustAck(false);
                }}
                onTrustAckChange={setArchiveTrustAck}
                onCancel={() => setInstallOpen(false)}
                onSubmit={handleInstallArchive}
              />
            ) : (
              <YamlInstallSection
                manifestYaml={manifestYaml}
                controlsYaml={controlsYaml}
                yamlTrustAck={yamlTrustAck}
                busy={busyId === "install"}
                onManifestChange={setManifestYaml}
                onControlsChange={setControlsYaml}
                onTrustAckChange={setYamlTrustAck}
                onCancel={() => setInstallOpen(false)}
                onSubmit={handleInstallYaml}
              />
            )}
          </div>
        </div>
      )}

      {detailTarget && (() => {
        const dPub = derivePublisherStatus(detailTarget.listing, detailTarget.versionEntry, t);
        const dBadges = deriveQualityBadges(detailTarget.listing, detailTarget.versionEntry, t);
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
            <div className="max-h-[90vh] w-full max-w-xl space-y-4 overflow-y-auto rounded-2xl bg-card p-6 shadow-2xl">
              <div className="flex items-start justify-between gap-2">
                <div>
                  <h2
                    id="marketplace-detail-dialog-title"
                    className="text-lg font-extrabold tracking-tight text-primary"
                  >
                    {detailTarget.listing.name}
                  </h2>
                  <p className="mt-0.5 font-mono text-[11px] text-muted">
                    {detailTarget.listing.plugin_id} · {detailTarget.listing.license} ·{" "}
                    {dPub.url ? (
                      <a
                        href={dPub.url}
                        target="_blank"
                        rel="noreferrer"
                        className="font-semibold text-primary hover:underline"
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
                  className="rounded-lg border border-line px-2.5 py-1 text-xs font-semibold text-muted hover:bg-surface-muted"
                >
                  {t("plugins.close")}
                </button>
              </div>
              <p className="text-xs leading-relaxed text-muted">{dPub.criteria}</p>
              <p className="text-xs leading-relaxed text-primary">
                {detailTarget.listing.description}
              </p>
              <div className="space-y-2 rounded-xl border border-line bg-surface-muted p-3">
                <div className="text-xs font-bold text-primary">{t("plugins.badgeCriteriaHeading")}</div>
                <ul className="space-y-1.5 text-[11px] text-muted">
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
                <div className="space-y-1.5 rounded-xl border border-line bg-card p-3 font-mono text-[11px] text-muted">
                  <div>{t("plugins.versionLabel")} {dVer.version}</div>
                  <div className="break-all">{t("plugins.commitLabel")} {dVer.commit_sha}</div>
                  <div className="break-all">{t("plugins.artifactHashLabel")} {dVer.artifact_sha256}</div>
                  <div className="break-all">{t("plugins.manifestHashLabel")} {dVer.manifest_sha256}</div>
                </div>
              )}
              {detailTarget.listing.permissions.length > 0 && (
                <div className="rounded-xl border border-line bg-surface-muted p-3 text-xs">
                  <div className="font-bold text-primary">{t("plugins.declaredPermissions")}</div>
                  <ul className="mt-1.5 space-y-1 text-muted">
                    {detailTarget.listing.permissions.map((perm) => (
                      <li key={perm.scope}>
                        <code className="font-mono font-semibold text-primary">{perm.scope}</code> —{" "}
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
                  className="rounded-xl border border-line-strong px-4 py-2 text-xs font-semibold text-primary"
                >
                  {t("plugins.close")}
                </button>
                {hasRole("admin") && dVer && !dRevoked && (
                  <button
                    type="button"
                    disabled={Boolean(dSame) || busyId === `mkt:${detailTarget.listing.plugin_id}`}
                    onClick={() => handleInstallFromMarketplace(detailTarget.listing, dVer.version)}
                    className={`rounded-xl px-4 py-2 text-xs font-semibold transition disabled:opacity-50 ${
                      dReviewed
                        ? "bg-action text-action-text hover:bg-action-hover"
                        : "bg-amber-700 text-white hover:bg-amber-800"
                    }`}
                  >
                    {dSame ? t("plugins.installedVersionLabel").replace("{version}", () => String(dVer.version)) : t("plugins.installVersionLabel").replace("{version}", () => String(dVer.version))}
                  </button>
                )}
              </div>
            </div>
          </div>
        );
      })()}

      {unverifiedTarget && (() => {
        const wReviewed = isReleaseReviewed(unverifiedTarget.listing, unverifiedTarget.versionEntry);
        const wBadges = deriveQualityBadges(unverifiedTarget.listing, unverifiedTarget.versionEntry, t);
        return (
        <div
          ref={unverifiedDialogRef}
          tabIndex={-1}
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-950/50 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-labelledby="unverified-plugin-dialog-title"
        >
          <div className="max-h-[90vh] w-full max-w-lg space-y-4 overflow-y-auto rounded-2xl border border-warning-line bg-card p-6 shadow-2xl">
            <div className="flex items-start gap-3">
              <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-warning-soft text-warning-strong">
                <AlertTriangle className="h-5 w-5" aria-hidden="true" />
              </div>
              <div>
                <h2
                  id="unverified-plugin-dialog-title"
                  className="text-lg font-extrabold tracking-tight text-primary"
                >
                  {wReviewed ? t("plugins.confirmUnsignedTitle") : t("plugins.confirmUnreviewedTitle")}
                </h2>
                <p className="mt-1 text-xs leading-relaxed text-muted">
                  <strong>{unverifiedTarget.listing.name}</strong> (
                  <code className="font-mono">
                    {unverifiedTarget.listing.plugin_id} v{unverifiedTarget.versionEntry.version}
                  </code>
                  ){" "}
                  {wReviewed
                    ? t("plugins.unsignedReleaseNote")
                    : t("plugins.unreviewedReleaseNote")}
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

            <div className="space-y-1.5 rounded-xl border border-warning-line bg-warning-soft p-3.5 text-xs text-warning-strong">
              <div>
                <strong>{t("plugins.pinnedCommitLabel")}</strong>{" "}
                <code className="font-mono">{unverifiedTarget.versionEntry.commit_sha}</code>
              </div>
              <div className="break-all">
                <strong>{t("plugins.artifactHashLabel")}</strong>{" "}
                <code className="font-mono">{unverifiedTarget.versionEntry.artifact_sha256}</code>
              </div>
              <div>
                <a
                  href={`${unverifiedTarget.listing.repository.replace(/\/$/, "")}/tree/${unverifiedTarget.versionEntry.commit_sha}`}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1 font-semibold text-primary underline"
                >
                  {t("plugins.inspectSource")}
                  <ExternalLink className="h-3 w-3" aria-hidden="true" />
                </a>
              </div>
            </div>

            {unverifiedTarget.listing.permissions.length > 0 && (
              <div className="rounded-xl border border-line bg-surface-muted p-3 text-xs">
                <div className="font-bold text-primary">{t("plugins.declaredPermissions")}</div>
                <ul className="mt-1.5 space-y-1 text-muted">
                  {unverifiedTarget.listing.permissions.map((perm) => (
                    <li key={perm.scope}>
                      <code className="font-mono font-semibold text-primary">{perm.scope}</code> —{" "}
                      {perm.reason}
                    </li>
                  ))}
                </ul>
              </div>
            )}

            <label className="flex items-start gap-2.5 text-xs leading-relaxed text-primary">
              <input
                type="checkbox"
                checked={unverifiedAccepted}
                onChange={(e) => setUnverifiedAccepted(e.target.checked)}
                className="mt-0.5 h-4 w-4 rounded border-line-strong text-primary"
              />
              <span>
                {wReviewed ? (
                  <>
                    {t("plugins.unsignedTrustPrefix")} <strong>{t("plugins.unsignedTrustEmphasis")}</strong> {t("plugins.unsignedTrustBody")} <strong>{t("plugins.osPrivilegesWarning")}</strong>.
                  </>
                ) : (
                  <>
                    {t("plugins.unreviewedTrustPrefix")} <strong>{t("plugins.asIsEmphasis")}</strong> {t("plugins.unreviewedTrustBody")} <strong>{t("plugins.osPrivilegesWarning")}</strong>{t("plugins.unreviewedTrustSuffix")}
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
                className="rounded-xl border border-line-strong px-4 py-2 text-xs font-semibold text-primary"
              >
                {t("settings.cancel")}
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
                {wReviewed ? t("plugins.installUnsigned") : t("plugins.installUnreviewed")}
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
          <div className="max-h-[90vh] w-full max-w-lg overflow-y-auto rounded-2xl bg-card p-6 shadow-2xl">
            <h2
              id="edit-instance-dialog-title"
              className="text-lg font-extrabold tracking-tight text-primary"
            >
              {t("plugins.configure")} {editingInstance.display_name}
            </h2>
            <p className="mt-1 text-xs text-muted">
              {t("plugins.editConfigurationHint")}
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
          <div className="w-full max-w-md space-y-4 rounded-2xl bg-card p-6 shadow-2xl">
            <h2
              id="uninstall-plugin-dialog-title"
              className="text-lg font-extrabold tracking-tight text-primary"
            >
              {t("plugins.removeDialogPrefix")}{uninstalling.name}&rdquo;?
            </h2>
            <p className="text-xs leading-relaxed text-muted">
              {t("plugins.removeWarningPrefix")} <code className="font-mono">{uninstalling.id}</code> {t("plugins.removeWarningSuffix")}
            </p>
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setUninstalling(null)}
                className="rounded-xl border border-line-strong px-4 py-2 text-xs font-semibold text-primary"
              >
                {t("settings.cancel")}
              </button>
              <button
                type="button"
                disabled={busyId === `cat:${uninstalling.id}`}
                onClick={handleConfirmUninstall}
                className="rounded-xl bg-rose-600 px-4 py-2 text-xs font-semibold text-white hover:bg-rose-700 disabled:opacity-60"
              >
                {t("plugins.removePermanently")}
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
          <div className="max-h-[90vh] w-full max-w-lg overflow-y-auto rounded-2xl bg-card p-6 shadow-2xl">
            <h2
              id="connect-plugin-dialog-title"
              className="text-lg font-extrabold tracking-tight text-primary"
            >
              {t("plugins.connectDialogPrefix")} {connecting.name}
            </h2>
            <p className="mt-1 text-xs text-muted">{t("plugins.readOnlyNote")}</p>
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
            className="w-full max-w-md space-y-4 rounded-2xl bg-card p-6 shadow-2xl"
          >
            <h2
              id="rotate-secret-dialog-title"
              className="text-lg font-extrabold tracking-tight text-primary"
            >
              {t("plugins.rotateSecretLabel")} {rotating.display_name}
            </h2>
            <div>
              <label htmlFor="rot-field" className="block text-xs font-bold text-primary">
                {t("plugins.secretFieldLabel")}
              </label>
              <select
                id="rot-field"
                value={rotateField}
                onChange={(e) => setRotateField(e.target.value)}
                className="mt-1 w-full rounded-xl border border-line-strong bg-card px-3.5 py-2 text-sm"
              >
                {rotating.configured_secret_fields.map((f) => (
                  <option key={f} value={f}>
                    {f}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label htmlFor="rot-val" className="block text-xs font-bold text-primary">
                {t("plugins.newSecretLabel")}
              </label>
              <input
                id="rot-val"
                type="password"
                required
                value={rotateValue}
                onChange={(e) => setRotateValue(e.target.value)}
                className="mt-1 w-full rounded-xl border border-line-strong px-3.5 py-2 text-sm"
              />
            </div>
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  setRotating(null);
                  setRotateValue("");
                }}
                className="rounded-xl border border-line-strong px-4 py-2 text-sm font-medium text-primary"
              >
                {t("settings.cancel")}
              </button>
              <button
                type="submit"
                disabled={busyId === rotating.id}
                className="rounded-xl bg-action px-4 py-2 text-sm font-semibold text-action-text hover:bg-action-hover"
              >
                {t("plugins.rotateAndEncrypt")}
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
          <div className="h-24 animate-pulse rounded-2xl bg-card" />
        </AppShell>
      }
    >
      <PluginsPageInner />
    </Suspense>
  );
}
