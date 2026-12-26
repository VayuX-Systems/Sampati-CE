import type { Config } from "tailwindcss";

/**
 * VayuX Design System tokens:
 * Deep Navy #1A3A6B / #0B1930, Saffron Gold #F2A33A, Carlito sans + tabular monospace.
 */
const config: Config = {
  content: ["./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        navy: {
          50: "#EEF2F8",
          100: "#D5E0EF",
          200: "#ACC1DF",
          300: "#7A9CCB",
          400: "#4A72AD",
          500: "#2B548F",
          600: "#1A3A6B",
          700: "#152F57",
          800: "#102443",
          900: "#0B1930",
          950: "#071020",
        },
        saffron: {
          50: "#FEF6EB",
          100: "#FDE8C9",
          200: "#FAD194",
          300: "#F6B95E",
          400: "#F2A33A",
          500: "#E0881A",
          600: "#B86B10",
          700: "#8F510B",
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
        card: "0 1px 2px rgba(11, 25, 48, 0.04), 0 4px 16px -4px rgba(11, 25, 48, 0.06)",
        "card-hover": "0 4px 12px rgba(11, 25, 48, 0.06), 0 12px 24px -6px rgba(26, 58, 107, 0.1)",
        glow: "0 0 24px -4px rgba(242, 163, 58, 0.35)",
      },
    },
  },
  plugins: [],
};

export default config;
