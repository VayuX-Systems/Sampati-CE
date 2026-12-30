import type { Config } from "tailwindcss";

/**
 * VayuX Design System tokens:
 * Ink #101014, Paper #FAFAF7, Seal Vermilion #C8102E, Carlito sans + tabular monospace.
 */
const config: Config = {
  content: ["./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        navy: {
          50: "#F4F4F2",
          100: "#E7E7E3",
          200: "#CFCFC9",
          300: "#A8A8A2",
          400: "#6E6E6A",
          500: "#3A3A40",
          600: "#101014",
          700: "#101014",
          800: "#101014",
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
