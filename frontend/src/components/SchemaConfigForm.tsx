"use client";

import React, { useState } from "react";
import { Lock } from "lucide-react";
import type { ConfigField, PluginManifest } from "@/lib/openapi.types";

interface SchemaConfigFormProps {
  manifest: PluginManifest;
  submitting: boolean;
  onCancel: () => void;
  onSubmit: (payload: {
    display_name: string;
    config: Record<string, unknown>;
    secrets: Record<string, string>;
  }) => Promise<void>;
}

/**
 * Dynamically renders a plugin configuration form directly from manifest.config_schema.
 * No per-plugin UI code ever lives in the dashboard.
 */
export function SchemaConfigForm({
  manifest,
  submitting,
  onCancel,
  onSubmit,
}: SchemaConfigFormProps) {
  const [displayName, setDisplayName] = useState(`${manifest.name}`);
  const [values, setValues] = useState<Record<string, unknown>>(() => {
    const initial: Record<string, unknown> = {};
    for (const f of manifest.config_schema) {
      if (!f.secret && f.default !== null && f.default !== undefined) {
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
      await onSubmit({ display_name: displayName.trim() || manifest.name, config, secrets });
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to save connection");
    }
  };

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      <div>
        <label htmlFor="display_name" className="block text-sm font-semibold text-navy-700">
          Connection name
        </label>
        <input
          id="display_name"
          type="text"
          required
          value={displayName}
          onChange={(e) => setDisplayName(e.target.value)}
          className="mt-1 w-full rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm text-navy-900 focus:border-navy-500"
        />
      </div>

      {manifest.config_schema.map((field) => (
        <div key={field.name}>
          <label
            htmlFor={`cfg-${field.name}`}
            className="flex items-center gap-1.5 text-sm font-semibold text-navy-700"
          >
            {field.secret && <Lock className="h-3.5 w-3.5 text-saffron-600" aria-hidden="true" />}
            <span>{field.label}</span>
            {field.required && <span className="text-red-600">*</span>}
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
              className="mt-1 w-full rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm text-navy-900"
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
              className="mt-1 w-full rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm text-navy-900"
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
              placeholder={field.placeholder ?? (field.secret ? "Stored encrypted at rest" : "")}
              value={String(values[field.name] ?? "")}
              onChange={(e) => handleFieldChange(field, e.target.value)}
              className="mt-1 w-full rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm text-navy-900"
            />
          )}
        </div>
      ))}

      {manifest.permissions.length > 0 && (
        <div className="rounded-lg border border-navy-100 bg-navy-50/70 p-3">
          <div className="text-xs font-semibold uppercase tracking-wide text-navy-700">
            Declared read-only permissions
          </div>
          <ul className="mt-1.5 space-y-1 text-xs text-navy-800">
            {manifest.permissions.map((perm) => (
              <li key={perm.scope}>
                <code className="rounded bg-white px-1.5 py-0.5 font-mono text-[11px] text-navy-700">
                  {perm.scope}
                </code>{" "}
                — {perm.reason}
              </li>
            ))}
          </ul>
        </div>
      )}

      {error && (
        <div role="alert" className="rounded-lg border border-red-200 bg-red-50 px-3 py-2 text-xs text-red-800">
          {error}
        </div>
      )}

      <div className="flex justify-end gap-2 pt-2">
        <button
          type="button"
          onClick={onCancel}
          className="rounded-lg border border-slate-300 bg-white px-4 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50"
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={submitting}
          className="rounded-lg bg-navy-600 px-4 py-2 text-sm font-semibold text-white hover:bg-navy-700 disabled:opacity-60"
        >
          {submitting ? "Connecting..." : "Save connection"}
        </button>
      </div>
    </form>
  );
}
