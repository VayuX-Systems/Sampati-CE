# Sampati logo and brand identity

Status: **final — the Monolith** (issue #45). A solid block (ink on light, paper on dark) with an
architectural S cut into it and one seal-vermilion block at the terminal:
the point where the record closes and is verified. Wired as the dashboard
favicon (`frontend/src/app/icon.svg`), the README header lockup, and the
assets below. Earlier concepts (`concept-*.svg`) are superseded and kept
only for history.

## Assets

- `logo.svg` — primary icon (full-bleed ink block)
- `logo-lockup-light.svg` — ink block + wordmark + "COMPLIANCE, PROVEN" tagline, for light backgrounds
- `logo-lockup-dark.svg` — paper (white) block with ink S + wordmark + tagline, for dark backgrounds; the README switches between the two with `prefers-color-scheme`
- Wordmark: sentence case "Sampati", tight tracking, never all-caps.
  The lockup wordmark is live text; outlined lettering is still to do
  before print/trademark filing.

## Palette

| Token | Value | Use |
|---|---|---|
| Ink | `#101014` | Primary, icon block, headings, sidebar |
| Paper | `#FAFAF7` | Light backgrounds |
| Seal Vermilion | `#C8102E` | Accent — seal point, verified state, primary actions |

Typography: Carlito, bold for the wordmark.

## Usage

- Clear space: at least the seal block's height on every side.
- Minimum size: icon 16px (favicon), lockup 96px wide.
- Single-colour: ink on light, paper on dark; the seal may drop to the
  same colour for print/stamps.
- Do not stretch, recolour outside the palette, or add drop shadows.
