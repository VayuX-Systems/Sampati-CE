# Sampati logo and brand identity — concepts for feedback

Status: **concepts for maintainer feedback** (issue #45, first acceptance
criterion). Nothing here is final. Concept A is wired as the dashboard
favicon (`frontend/src/app/icon.svg`, Next.js icon convention) so it can
be judged in place; README/dashboard-header wiring and PNG exports wait
for a chosen concept. The wordmark in the lockups is live text, not
outlined type — final assets need outlined/vectorised lettering.

## Concepts

- **A — Ledger S** (`concept-a-ledger-s.svg`): three ledger bars, the
  middle one shorter and orange, suggesting an "S" and a checklist that
  is almost complete. Reads at 16px; works single-colour.
- **B — Posture ring** (`concept-b-posture-ring.svg`): the dashboard's
  posture ring with a check. Most literal about compliance posture;
  the check is the part most likely to look generic at small sizes.
- **C — Layered ledger** (`concept-c-layered-ledger.svg`): stacked
  ledger layers rising to an orange dot (sampati = wealth/assets,
  accumulated and accounted). Lightest feel; needs a dark variant.

No shield/lock clip-art, no hooded-hacker or Matrix stereotypes, per the
issue direction. Trustworthy, modern, technical; India-first,
local-first, open source, by VayuX Systems.

## Palette and typography

| Token | Value | Use |
|---|---|---|
| VayuX navy | `#1A3A6B` | Primary, icon background, headings |
| VayuX orange | `#F2A33A` | Accent only — one element per lockup |
| Ink | `#0B1930` | Dark backgrounds, body text on light |
| Surface | `#F3F6FB` | Light backgrounds |

Typography: Carlito (the existing VayuX/dashboard typeface), bold for
the wordmark, sentence case ("Sampati", never all-caps).

## Usage guidance (draft)

- Clear space: at least the height of one ledger bar on every side.
- Minimum size: icon 16px (favicon), lockup 96px wide.
- Single-colour: navy on light, white on dark; orange may drop to the
  same colour for print/stamps.
- Do not stretch, recolour outside the palette, add drop shadows, or
  place the light lockup on orange.

## Remaining for final release

- [ ] Maintainer picks/refines a concept from A/B/C
- [ ] Outlined wordmark, final SVG set (primary, icon-only, light/dark)
- [ ] PNG exports at common sizes (16/32/180/512)
- [ ] Wired into README header and dashboard header
- [ ] Small-size and single-colour checks recorded
