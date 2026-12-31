import type { Config } from "tailwindcss";

/**
 * VayuX Design System tokens:
 * Ink #101014, Paper #FAFAF7, Seal Vermilion #C8102E, Carlito sans + tabular monospace.
 */
const config: Config = {
  darkMode: "class",
  content: ["./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        // Semantic theme tokens (see globals.css): these flip with
        // data-theme, so pages never hard-code light surfaces.
        surface: "var(--surface-bg)",
        // Fixed brand anchors for always-ink panels (demo banner, sidebar).
        paper: "#FAFAF7",
        ink: "#101014",
        card: "var(--surface-card)",
        "surface-muted": "var(--surface-muted)",
        "surface-strong": "var(--surface-strong)",
        primary: "var(--text-primary)",
        muted: "var(--text-muted)",
        faint: "var(--text-faint)",
        line: "var(--border-subtle)",
        action: { DEFAULT: "var(--action-bg)", hover: "var(--action-bg-hover)", text: "var(--action-text)" },
        "line-strong": "var(--border-strong)",
        accent: {
          DEFAULT: "#C8102E",
          soft: "var(--accent-soft)",
          strong: "var(--accent-strong)",
          line: "var(--accent-line)",
        },
        danger: { soft: "var(--danger-soft)", strong: "var(--danger-strong)", line: "var(--danger-line)" },
        success: { soft: "var(--success-soft)", strong: "var(--success-strong)", line: "var(--success-line)" },
        warning: { soft: "var(--warning-soft)", strong: "var(--warning-strong)", line: "var(--warning-line)" },
        info: { soft: "var(--info-soft)", strong: "var(--info-strong)", line: "var(--info-line)" },
        navy: {
          50: "#F4F4F2",
          100: "#E7E7E3",
          200: "#CFCFC9",
          300: "#A8A8A2",
          400: "#7A7A76",
          500: "#4A4A52",
          600: "#2E2E36",
          700: "#23232B",
          800: "#1A1A20",
          900: "#101014",
          950: "#0A0A0D",
        },
        saffron: {
          50: "#FDF0F2",
          100: "#F9D6DC",
          200: "#F2A9B6",
          300: "#E56B81",
          400: "#C8102E",
          500: "#A80D27",
          600: "#8C0A20",
          700: "#6E0819",
        },
      },
      fontFamily: {
        sans: [
          "Carlito",
          "Inter",
          "Calibri",
          "Liberation Sans",
          "system-ui",
          "-apple-system",
          "sans-serif",
        ],
        mono: [
          "JetBrains Mono",
          "ui-monospace",
          "SFMono-Regular",
          "Menlo",
          "Monaco",
          "Consolas",
          "monospace",
        ],
      },
      boxShadow: {
        card: "0 1px 2px rgba(16, 16, 20, 0.04), 0 4px 16px -4px rgba(16, 16, 20, 0.06)",
        "card-hover": "0 4px 12px rgba(16, 16, 20, 0.06), 0 12px 24px -6px rgba(16, 16, 20, 0.1)",
        glow: "0 0 24px -4px rgba(200, 16, 46, 0.35)",
      },
    },
  },
  plugins: [],
};

export default config;
