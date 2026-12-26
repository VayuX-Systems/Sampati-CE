"use client";

import React, { useState } from "react";
import { Lock } from "lucide-react";
import type { ConfigField, PluginManifest } from "@/lib/openapi.types";

interface SchemaConfigFormProps {
  manifest: PluginManifest;
  mode?: "create" | "edit";
  initialDisplayName?: string;
  initialConfig?: Record<string, unknown>;
  initialScheduleCron?: string | null;
  submitting: boolean;
  onCancel: () => void;
  onSubmit: (payload: {
    display_name: string;
    config: Record<string, unknown>;
    secrets: Record<string, string>;
    schedule_cron?: string | null;
  }) => Promise<void>;
}

export function SchemaConfigForm({
  manifest,
  mode = "create",
  initialDisplayName,
  initialConfig,
  initialScheduleCron,
  submitting,
  onCancel,
  onSubmit,
}: SchemaConfigFormProps) {
  const [displayName, setDisplayName] = useState(initialDisplayName || `${manifest.name}`);
  const [scheduleCron, setScheduleCron] = useState(
    initialScheduleCron !== undefined ? initialScheduleCron || "" : "0 */6 * * *"
  );
  const [values, setValues] = useState<Record<string, unknown>>(() => {
    const initial: Record<string, unknown> = {};
    for (const f of manifest.config_schema) {
      if (!f.secret && initialConfig && initialConfig[f.name] !== undefined) {
        initial[f.name] = initialConfig[f.name];
      } else if (!f.secret && f.default !== null && f.default !== undefined) {
        initial[f.name] = f.default;
      } else if (f.type === "boolean") {
        initial[f.name] = false;
      } else {
        initial[f.name] = "";
      }
    }
    return initial;
  });
  const [error, setError] = useState<string | null>(null);

  const handleFieldChange = (field: ConfigField, next: unknown) => {
    setValues((prev) => ({ ...prev, [field.name]: next }));
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    const config: Record<string, unknown> = {};
    const secrets: Record<string, string> = {};

    for (const f of manifest.config_schema) {
      const raw = values[f.name];
      if (f.secret) {
        if (mode === "edit") {
          continue;
        }
        const str = String(raw ?? "");
        if (f.required && !str) {
          setError(`Field "${f.label}" is required.`);
          return;
        }
        if (str) secrets[f.name] = str;
      } else if (f.type === "integer") {
        if (raw === "" || raw === undefined || raw === null) {
          if (f.required) {
            setError(`Field "${f.label}" is required.`);
            return;
          }
        } else {
          config[f.name] = Number(raw);
        }
      } else if (f.type === "boolean") {
        config[f.name] = Boolean(raw);
      } else {
        const str = String(raw ?? "");
        if (f.required && !str.trim()) {
          setError(`Field "${f.label}" is required.`);
          return;
        }
        if (str !== "") config[f.name] = str;
      }
    }

    try {
      await onSubmit({
        display_name: displayName.trim() || manifest.name,
        config,
        secrets,
        schedule_cron: scheduleCron.trim() || null,
      });
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to save connection");
    }
  };

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      <div>
        <label htmlFor="display_name" className="block text-xs font-bold uppercase tracking-wide text-navy-800">
          Connection name
        </label>
        <input
          id="display_name"
          type="text"
          required
          value={displayName}
          onChange={(e) => setDisplayName(e.target.value)}
          className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3.5 py-2 text-sm text-navy-900 focus:border-navy-500 focus:bg-white"
        />
      </div>

      {manifest.config_schema
        .filter((f) => !(mode === "edit" && f.secret))
        .map((field) => (
        <div key={field.name}>
          <label
            htmlFor={`cfg-${field.name}`}
            className="flex items-center gap-1.5 text-xs font-bold text-navy-800"
          >
            {field.secret && <Lock className="h-3.5 w-3.5 text-saffron-600" aria-hidden="true" />}
            <span>{field.label}</span>
            {field.required && <span className="text-rose-600">*</span>}
          </label>
          {field.description && (
            <p className="mt-0.5 text-xs text-slate-500">{field.description}</p>
          )}

          {field.type === "select" ? (
            <select
              id={`cfg-${field.name}`}
              required={field.required}
              value={String(values[field.name] ?? "")}
              onChange={(e) => handleFieldChange(field, e.target.value)}
              className="mt-1 w-full rounded-xl border border-slate-300 bg-white px-3.5 py-2 text-sm text-navy-900"
            >
              <option value="">Select...</option>
              {field.options.map((opt) => (
                <option key={opt} value={opt}>
                  {opt}
                </option>
              ))}
            </select>
          ) : field.type === "boolean" ? (
            <label className="mt-1 inline-flex items-center gap-2 text-sm text-navy-800">
              <input
                id={`cfg-${field.name}`}
                type="checkbox"
                checked={Boolean(values[field.name])}
                onChange={(e) => handleFieldChange(field, e.target.checked)}
                className="h-4 w-4 rounded border-slate-300 text-navy-600"
              />
              Enable
            </label>
          ) : field.type === "textarea" ? (
            <textarea
              id={`cfg-${field.name}`}
              required={field.required}
              rows={3}
              placeholder={field.placeholder ?? ""}
              value={String(values[field.name] ?? "")}
              onChange={(e) => handleFieldChange(field, e.target.value)}
              className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3.5 py-2 text-sm text-navy-900 focus:bg-white"
            />
          ) : (
            <input
              id={`cfg-${field.name}`}
              type={
                field.secret
                  ? "password"
                  : field.type === "integer"
                    ? "number"
                    : field.type === "url"
                      ? "url"
                      : "text"
              }
              required={field.required}
              min={field.min_value ?? undefined}
              max={field.max_value ?? undefined}
              placeholder={field.placeholder ?? (field.secret ? "Stored encrypted at rest (AES-256-GCM)" : "")}
              value={String(values[field.name] ?? "")}
              onChange={(e) => handleFieldChange(field, e.target.value)}
              className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3.5 py-2 text-sm text-navy-900 focus:bg-white"
            />
          )}
        </div>
      ))}

      <div>
        <label htmlFor="schedule_cron" className="block text-xs font-bold uppercase tracking-wide text-navy-800">
          Scheduled collection cadence (UTC)
        </label>
        <input
          id="schedule_cron"
          type="text"
          placeholder="0 */6 * * * (leave blank to disable cron)"
          value={scheduleCron}
          onChange={(e) => setScheduleCron(e.target.value)}
          className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50/50 px-3.5 py-2 font-mono text-xs text-navy-900 focus:border-navy-500 focus:bg-white"
        />
      </div>

      {manifest.permissions.length > 0 && (
        <div className="rounded-xl border border-navy-200/80 bg-navy-50/70 p-3.5">
          <div className="text-[11px] font-bold uppercase tracking-wider text-navy-700">
            Declared read-only permissions
          </div>
          <ul className="mt-2 space-y-1.5 text-xs text-navy-900">
            {manifest.permissions.map((perm) => (
              <li key={perm.scope} className="flex flex-wrap items-center gap-1.5">
                <code className="rounded-md border border-navy-200/70 bg-white px-1.5 py-0.5 font-mono text-[11px] font-semibold text-navy-700">
                  {perm.scope}
                </code>
                <span className="text-slate-600">— {perm.reason}</span>
              </li>
            ))}
          </ul>
        </div>
      )}

      {error && (
        <div role="alert" className="rounded-xl border border-rose-200 bg-rose-50 px-3.5 py-2 text-xs text-rose-800">
          {error}
        </div>
      )}

      <div className="flex justify-end gap-2 pt-2">
        <button
          type="button"
          onClick={onCancel}
          className="rounded-xl border border-slate-300 px-4 py-2 text-sm font-medium text-slate-700 transition hover:bg-slate-50"
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={submitting}
          className="rounded-xl bg-navy-600 px-4 py-2 text-sm font-semibold text-white shadow-sm transition hover:bg-navy-700 disabled:opacity-60"
        >
          {submitting ? "Saving..." : mode === "edit" ? "Update configuration" : "Save connection"}
        </button>
      </div>
    </form>
  );
}
