import React from "react";

/**
 * The Sampati Monolith mark — the same geometry as docs/brand/logo.svg
 * and the browser-tab icon: a squared "S" ledger path with the Seal
 * Vermilion block. Vector, so it stays crisp at sidebar/mobile sizes.
 *
 * tone="paper" for always-ink panels (sidebar, mobile header, login
 * header); tone="auto" flips with the theme tokens on themed surfaces
 * (loading screen), so the square never blends into the background.
 */
export function BrandMark({
  className = "h-10 w-10",
  tone = "paper",
}: {
  className?: string;
  tone?: "paper" | "auto";
}) {
  const square = tone === "paper" ? "#FAFAF7" : "var(--text-primary)";
  const path = tone === "paper" ? "#101014" : "var(--surface-bg)";
  return (
    <svg
      viewBox="0 0 120 120"
      className={className}
      role="img"
      aria-label="Sampati"
      focusable="false"
    >
      <rect width="120" height="120" rx="18" fill={square} />
      <path d="M86 34 H34 V60 H86 V86 H46" fill="none" stroke={path} strokeWidth="13" />
      <rect x="34" y="79.5" width="13" height="13" fill="#C8102E" />
    </svg>
  );
}
