import type { Config } from "tailwindcss";

/**
 * VayuX Design System tokens (Slide 20):
 * Navy #1A3A6B, Orange #F2A33A, Carlito font.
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
        sans: ["Carlito", "Calibri", "Liberation Sans", "system-ui", "-apple-system", "sans-serif"],
        mono: ["ui-monospace", "SFMono-Regular", "Menlo", "Monaco", "Consolas", "monospace"],
      },
    },
  },
  plugins: [],
};

export default config;
