# Dashboard design system and redesign direction

Status: design-system foundation and direction for the final-release
redesign (issue #46). The beta screens are **not** rebuilt yet; this
document plus the tokens in `frontend/src/app/globals.css` are the
approved-direction starting point the rebuild builds on. Claiming a
complete redesign before the screens change would be dishonest.

## Design tokens (landed in globals.css)

Colour, type, spacing, radius and focus tokens are CSS variables with
light values on `:root` and dark values under
`prefers-color-scheme: dark` and `[data-theme="dark"]`, aligned with
the brand palette in `docs/brand/README.md` (ink `#101014`, paper
`#FAFAF7`, seal vermilion `#C8102E`, Carlito). Existing screens keep working because the legacy
variable names are preserved.

## Core screens and information architecture

| Screen | Job | Scales by |
|---|---|---|
| Overview / posture | Score, per-framework progress, severity | Framework cards collapse past 8 packs |
| Controls | Filter by framework/status/owner | Server-side filters, saved views later |
| Findings | Triage, owner, due date | Severity + status grouping |
| Evidence | Collected/manual, expiry | Expiry-first sorting |
| Policies / Risks / Assets | Registers from issues #54-#56 | Same table pattern as Findings |
| Plugins / marketplace | Install, configure, health | Category grouping |
| Exports | PDF/CSV/JSON, signed evidence packs (#51) | History with checksums |
| Settings | Users, notifications (#57), backup (#60) | Sectioned, no single mega-form |

Mock direction: left navigation (collapsible), top bar with entity,
search and theme toggle, content max-width with dense tables on
desktop and card lists below tablet width. Posture ring stays the
overview hero; heatmap (risks) and acknowledgement rate (policies)
reuse the same card shell.

## Non-negotiables for the rebuild

- Accessibility: keyboard-only flow for core tasks, visible focus
  (token `--focus-ring`), contrast-checked pairs, screen-reader labels
  on icon buttons and charts, `prefers-reduced-motion` respected.
- i18n-ready: every string through the locale system, RTL-safe layout
  (logical CSS properties, no hard-coded left/right).
- Performance: no layout shift on data load (skeletons with fixed
  heights), fast first load on modest self-hosted hardware.
- No feature regressions: every beta flow has an equivalent in the new
  IA before the old screen is removed; CI (lint, typecheck, unit,
  build) stays green per screen migration.
- CE/EE boundary: single-entity CE only; multi-client, auditor portal
  and white-label surfaces are EE and must not be designed into CE.

## Migration order

1. Tokens + component shell (this step).
2. Overview, Controls, Findings (highest traffic).
3. Evidence, Exports, Plugins.
4. Policies, Risks, Assets, Settings.
5. Dark theme polish, tablet pass, accessibility audit.
