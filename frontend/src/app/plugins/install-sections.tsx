"use client";

import React from "react";
import { Upload } from "lucide-react";

/**
 * Plugin installation sections, extracted from the plugins page so each
 * install path is independently readable and testable. Behaviour and markup
 * are unchanged from the page; state stays owned by the page and is passed
 * in through typed props.
 */

export function TrustAcknowledgement({
  checked,
  onChange,
  children,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  children: React.ReactNode;
}) {
  return (
    <label className="flex items-start gap-2 rounded-xl border border-amber-200 bg-amber-50/70 p-2.5 text-[11px] text-amber-900">
      <input
        type="checkbox"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
        className="mt-0.5 h-3.5 w-3.5 rounded border-amber-300 text-navy-600"
      />
      <span>{children}</span>
    </label>
  );
}

export function ArchiveInstallSection({
  archiveFile,
  archiveTrustAck,
  busy,
  archiveInputRef,
  onFileChange,
  onTrustAckChange,
  onCancel,
  onSubmit,
}: {
  archiveFile: File | null;
  archiveTrustAck: boolean;
  busy: boolean;
  archiveInputRef: React.RefObject<HTMLInputElement | null>;
  onFileChange: (file: File | null) => void;
  onTrustAckChange: (checked: boolean) => void;
  onCancel: () => void;
  onSubmit: (event: React.FormEvent) => void;
}) {
  return (
    <form
      id="install-panel-archive"
      role="tabpanel"
      aria-labelledby="install-tab-archive"
      onSubmit={onSubmit}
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
          onChange={(e) => onFileChange(e.target.files?.[0] || null)}
          className="mt-1.5 w-full rounded-xl border border-dashed border-navy-300 bg-navy-50/30 px-3.5 py-3 text-xs file:mr-3 file:rounded-lg file:border-0 file:bg-navy-600 file:px-3 file:py-1.5 file:text-xs file:font-semibold file:text-white hover:file:bg-navy-700"
        />
      </div>

      <TrustAcknowledgement checked={archiveTrustAck} onChange={onTrustAckChange}>
        I understand uploaded subprocess plugins run with the{" "}
        <strong>same OS user privileges as the Sampati backend</strong> (no OS-level
        sandbox) and should only be installed from trusted, reviewed sources.
      </TrustAcknowledgement>

      <div className="flex justify-end gap-2">
        <button
          type="button"
          onClick={onCancel}
          className="rounded-xl border border-slate-300 px-4 py-2 text-xs font-semibold text-slate-700"
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={!archiveFile || !archiveTrustAck || busy}
          className="inline-flex items-center gap-1.5 rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white hover:bg-navy-700 disabled:opacity-60"
        >
          <Upload className="h-3.5 w-3.5" aria-hidden="true" />
          {busy ? "Validating & Installing..." : "Install Plugin Package"}
        </button>
      </div>
    </form>
  );
}

export function YamlInstallSection({
  manifestYaml,
  controlsYaml,
  yamlTrustAck,
  busy,
  onManifestChange,
  onControlsChange,
  onTrustAckChange,
  onCancel,
  onSubmit,
}: {
  manifestYaml: string;
  controlsYaml: string;
  yamlTrustAck: boolean;
  busy: boolean;
  onManifestChange: (value: string) => void;
  onControlsChange: (value: string) => void;
  onTrustAckChange: (checked: boolean) => void;
  onCancel: () => void;
  onSubmit: (event: React.FormEvent) => void;
}) {
  return (
    <form
      id="install-panel-yaml"
      role="tabpanel"
      aria-labelledby="install-tab-yaml"
      onSubmit={onSubmit}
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
                if (f) onManifestChange(await f.text());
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
                if (f) onControlsChange(await f.text());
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
          onChange={(e) => onManifestChange(e.target.value)}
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
          onChange={(e) => onControlsChange(e.target.value)}
          placeholder="controls: ..."
          className="mt-1 w-full rounded-xl border border-slate-300 bg-slate-50 p-3 font-mono text-xs text-navy-900 focus:bg-white"
        />
      </div>

      <TrustAcknowledgement checked={yamlTrustAck} onChange={onTrustAckChange}>
        I understand uploaded compliance packs execute rule/subprocess definitions with
        the <strong>same OS user privileges as the Sampati backend</strong> (no OS-level
        sandbox) and are reviewed by me before installation.
      </TrustAcknowledgement>

      <div className="flex justify-end gap-2">
        <button
          type="button"
          onClick={onCancel}
          className="rounded-xl border border-slate-300 px-4 py-2 text-xs font-semibold text-slate-700"
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={!yamlTrustAck || busy}
          className="inline-flex items-center gap-1.5 rounded-xl bg-navy-600 px-4 py-2 text-xs font-semibold text-white hover:bg-navy-700 disabled:opacity-60"
        >
          <Upload className="h-3.5 w-3.5" aria-hidden="true" />
          {busy ? "Validating..." : "Install YAML Pack"}
        </button>
      </div>
    </form>
  );
}
