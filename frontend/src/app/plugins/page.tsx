"use client";

import React, { useEffect, useState } from "react";
import { Activity, KeyRound, Play, Power, RefreshCw, Trash2 } from "lucide-react";
import { AppShell } from "@/components/AppShell";
import { SchemaConfigForm } from "@/components/SchemaConfigForm";
import { t } from "@/i18n";
import { api } from "@/lib/api-client";
import { useAuth } from "@/lib/auth-context";
import type { JobRun, PluginInstance, PluginManifest } from "@/lib/openapi.types";

export default function PluginsPage() {
  const { hasRole } = useAuth();
  const [catalog, setCatalog] = useState<PluginManifest[]>([]);
  const [loadErrors, setLoadErrors] = useState<Array<Record<string, string>>>([]);
  const [instances, setInstances] = useState<PluginInstance[]>([]);
  const [jobs, setJobs] = useState<JobRun[]>([]);
  const [connecting, setConnecting] = useState<PluginManifest | null>(null);
  const [rotating, setRotating] = useState<PluginInstance | null>(null);
  const [rotateField, setRotateField] = useState("");
  const [rotateValue, setRotateValue] = useState("");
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
      setLoadErrors(cat.load_errors || []);
      setInstances(inst);
      setJobs(jobRows);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load plugins");
    }
  };

  useEffect(() => {
    load();
  }, []);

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
      setMessage(`Connected ${connecting.name}. Secrets encrypted at rest.`);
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
      setMessage(`Health check ${res.ok ? "OK" : "FAILED"}: ${res.message}`);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Health test failed");
    } finally {
      setBusyId(null);
    }
  };

  const handleCollect = async (id: string) => {
    setBusyId(id);
    setError(null);
    setMessage(null);
    try {
      const res = await api.collectPluginInstance(id, "sync");
      setMessage(`Collection ${res.status}. Findings updated deterministically.`);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Collection failed");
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
      setMessage("Plugin connection removed.");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Delete failed");
    } finally {
      setBusyId(null);
    }
  };

  return (
    <AppShell>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-bold text-navy-900">{t("plugins.title")}</h1>
          <p className="mt-1 text-sm text-slate-600">{t("plugins.subtitle")}</p>
        </div>
        {hasRole("admin") && (
          <button
            type="button"
            disabled={busyId === "sync"}
            onClick={handleSyncPlugins}
            className="inline-flex items-center gap-2 rounded-lg border border-navy-200 bg-white px-3.5 py-2 text-xs font-semibold text-navy-800 hover:bg-navy-50 disabled:opacity-60"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${busyId === "sync" ? "animate-spin" : ""}`} aria-hidden="true" />
            Sync &amp; prune plugins
          </button>
        )}
      </div>

      {loadErrors.length > 0 && (
        <div role="alert" className="mt-4 rounded-lg border border-amber-200 bg-amber-50 px-4 py-2.5 text-xs text-amber-900">
          <strong>Plugin load errors:</strong>{" "}
          {loadErrors.map((le) => `${le.name}: ${le.error}`).join(" | ")}
        </div>
      )}

      {message && (
        <div role="status" className="mt-4 rounded-lg border border-emerald-200 bg-emerald-50 px-4 py-2.5 text-sm text-emerald-800">
          {message}
        </div>
      )}
      {error && (
        <div role="alert" className="mt-4 rounded-lg border border-red-200 bg-red-50 px-4 py-2.5 text-sm text-red-800">
          {error}
        </div>
      )}

      <section className="mt-6">
        <h2 className="text-base font-bold text-navy-900">{t("plugins.instancesHeading")}</h2>
        {instances.length === 0 ? (
          <div className="mt-3 rounded-xl border border-dashed border-slate-300 bg-white p-6 text-sm text-slate-500">
            No platform plugins configured yet. Select a platform plugin below to generate its configuration form from the manifest.
          </div>
        ) : (
          <div className="mt-3 grid gap-4 md:grid-cols-2">
            {instances.map((inst) => (
              <div
                key={inst.id}
                className={`rounded-xl border border-slate-200 bg-white p-5 shadow-sm ${inst.enabled ? "" : "opacity-75"}`}
              >
                <div className="flex items-start justify-between gap-2">
                  <div>
                    <h3 className="font-bold text-navy-900">
                      {inst.display_name}{" "}
                      {!inst.enabled && (
                        <span className="ml-1 rounded bg-slate-200 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-slate-600">
                          Paused
                        </span>
                      )}
                    </h3>
                    <div className="font-mono text-xs text-slate-500">
                      {inst.plugin_id} v{inst.plugin_version}
                    </div>
                  </div>
                  <span
                    className={`rounded-full px-2.5 py-0.5 text-xs font-semibold capitalize ${
                      inst.status === "healthy"
                        ? "bg-emerald-100 text-emerald-800"
                        : inst.status === "degraded"
                          ? "bg-amber-100 text-amber-800"
                          : inst.status === "error"
                            ? "bg-red-100 text-red-800"
                            : "bg-slate-100 text-slate-700"
                    }`}
                  >
                    {inst.status}
                  </span>
                </div>

                {inst.last_error && (
                  <p className="mt-2 rounded bg-red-50 px-2.5 py-1.5 text-xs text-red-700">
                    {inst.last_error}
                  </p>
                )}

                <div className="mt-3 text-xs text-slate-500">
                  Secrets encrypted: {inst.configured_secret_fields.join(", ") || "none"} · Last collected:{" "}
                  {inst.last_collected_at ? new Date(inst.last_collected_at).toLocaleString() : "never"}
                </div>

                {hasRole("editor") && (
                  <div className="mt-4 flex flex-wrap gap-2">
                    <button
                      type="button"
                      disabled={busyId === inst.id}
                      onClick={() => handleTest(inst.id)}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-slate-300 bg-white px-3 py-1.5 text-xs font-semibold text-navy-800 hover:bg-slate-50"
                    >
                      <Activity className="h-3.5 w-3.5" aria-hidden="true" />
                      {t("plugins.testHealth")}
                    </button>
                    <button
                      type="button"
                      disabled={busyId === inst.id}
                      onClick={() => handleCollect(inst.id)}
                      className="inline-flex items-center gap-1.5 rounded-lg bg-navy-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-navy-700"
                    >
                      <Play className="h-3.5 w-3.5" aria-hidden="true" />
                      {t("plugins.collectNow")}
                    </button>
                    {hasRole("admin") && (
                      <>
                        {inst.configured_secret_fields.length > 0 && (
                          <button
                            type="button"
                            disabled={busyId === inst.id}
                            onClick={() => {
                              setRotating(inst);
                              setRotateField(inst.configured_secret_fields[0]);
                            }}
                            className="inline-flex items-center gap-1 rounded-lg border border-saffron-300 bg-saffron-50 px-2.5 py-1.5 text-xs font-semibold text-saffron-700 hover:bg-saffron-100"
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
                          className="inline-flex items-center gap-1 rounded-lg border border-slate-300 px-2.5 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50"
                        >
                          <Power className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                        <button
                          type="button"
                          disabled={busyId === inst.id}
                          onClick={() => handleDelete(inst.id)}
                          aria-label={`Delete ${inst.display_name}`}
                          className="ml-auto inline-flex items-center gap-1 rounded-lg border border-red-200 px-2.5 py-1.5 text-xs font-medium text-red-700 hover:bg-red-50"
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
        <h2 className="text-base font-bold text-navy-900">{t("plugins.catalogHeading")}</h2>
        {catalog.length === 0 ? (
          <div className="mt-3 rounded-xl border border-dashed border-slate-300 bg-white p-6 text-sm text-slate-600">
            No platform or compliance plugins are installed yet. Install plugin packages built with{" "}
            <code className="rounded bg-slate-100 px-1.5 py-0.5 font-mono text-xs">sampati-sdk</code>{" "}
            into the backend environment, then click <strong>Sync &amp; prune plugins</strong> (or restart the API/worker).
          </div>
        ) : (
          <div className="mt-3 grid gap-4 md:grid-cols-2">
          {catalog.map((p) => (
            <div key={p.id} className="flex flex-col rounded-xl border border-slate-200 bg-white p-5 shadow-sm">
              <div className="flex items-start justify-between gap-2">
                <div>
                  <h3 className="font-bold text-navy-900">{p.name}</h3>
                  <div className="font-mono text-xs text-slate-500">
                    {p.id} · v{p.version} · {p.license}
                  </div>
                </div>
                <div className="flex flex-col items-end gap-1">
                  <span className="rounded bg-navy-50 px-2 py-0.5 text-[11px] font-semibold uppercase text-navy-700">
                    {p.plugin_type}
                  </span>
                  {p.is_reference_fixture && (
                    <span className="rounded bg-saffron-100 px-2 py-0.5 text-[10px] font-semibold text-saffron-700">
                      {t("plugins.referenceBadge")}
                    </span>
                  )}
                </div>
              </div>
              <p className="mt-2 flex-1 text-xs text-slate-600">{p.description}</p>
              <div className="mt-3 text-[11px] text-slate-500">
                {p.plugin_type === "platform"
                  ? `Emits: ${p.provides_evidence_types.join(", ")}`
                  : `Framework: ${p.framework} v${p.framework_version}`}
              </div>
              {p.plugin_type === "platform" && hasRole("admin") && (
                <div className="mt-4">
                  <button
                    type="button"
                    onClick={() => setConnecting(p)}
                    className="rounded-lg bg-navy-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-navy-700"
                  >
                    {t("plugins.connect")}
                  </button>
                </div>
              )}
            </div>
          ))}
          </div>
        )}
      </section>

      <section className="mt-8 rounded-xl border border-slate-200 bg-white p-5 shadow-sm">
        <h2 className="text-base font-bold text-navy-900">Recent collection & evaluation jobs</h2>
        {jobs.length === 0 ? (
          <p className="mt-2 text-xs text-slate-500">No job runs recorded yet.</p>
        ) : (
          <div className="mt-3 overflow-x-auto">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-slate-200 text-slate-500">
                <tr>
                  <th className="py-2 pr-4">Type</th>
                  <th className="py-2 pr-4">Status</th>
                  <th className="py-2 pr-4">Attempts</th>
                  <th className="py-2 pr-4">Created</th>
                  <th className="py-2">Error</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-100">
                {jobs.slice(0, 15).map((j) => (
                  <tr key={j.id}>
                    <td className="py-2 pr-4 font-mono text-navy-700">{j.job_type}</td>
                    <td className="py-2 pr-4 font-semibold capitalize">{j.status}</td>
                    <td className="py-2 pr-4">{j.attempts}</td>
                    <td className="py-2 pr-4 text-slate-500">
                      {new Date(j.created_at).toLocaleString()}
                    </td>
                    <td className="py-2 text-red-600">{j.error_message || "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      {connecting && (
        <div
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-900/40 p-4"
          role="dialog"
          aria-modal="true"
          aria-label={`Connect ${connecting.name}`}
        >
          <div className="max-h-[90vh] w-full max-w-lg overflow-y-auto rounded-2xl bg-white p-6 shadow-2xl">
            <h2 className="text-lg font-bold text-navy-900">Connect {connecting.name}</h2>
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
          className="fixed inset-0 z-40 flex items-center justify-center bg-navy-900/40 p-4"
          role="dialog"
          aria-modal="true"
          aria-label={`Rotate secret for ${rotating.display_name}`}
        >
          <form
            onSubmit={handleRotateSubmit}
            className="w-full max-w-md space-y-4 rounded-2xl bg-white p-6 shadow-2xl"
          >
            <h2 className="text-lg font-bold text-navy-900">Rotate secret: {rotating.display_name}</h2>
            <div>
              <label htmlFor="rot-field" className="block text-xs font-semibold text-navy-800">
                Secret field
              </label>
              <select
                id="rot-field"
                value={rotateField}
                onChange={(e) => setRotateField(e.target.value)}
                className="mt-1 w-full rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm"
              >
                {rotating.configured_secret_fields.map((f) => (
                  <option key={f} value={f}>
                    {f}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label htmlFor="rot-val" className="block text-xs font-semibold text-navy-800">
                New secret value
              </label>
              <input
                id="rot-val"
                type="password"
                required
                value={rotateValue}
                onChange={(e) => setRotateValue(e.target.value)}
                className="mt-1 w-full rounded-lg border border-slate-300 px-3 py-2 text-sm"
              />
            </div>
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  setRotating(null);
                  setRotateValue("");
                }}
                className="rounded-lg border border-slate-300 px-4 py-2 text-sm font-medium text-slate-700"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={busyId === rotating.id}
                className="rounded-lg bg-navy-600 px-4 py-2 text-sm font-semibold text-white hover:bg-navy-700"
              >
                Rotate & encrypt
              </button>
            </div>
          </form>
        </div>
      )}
    </AppShell>
  );
}
