# 05 — Frontend Architecture

The Community Edition dashboard (`frontend/`) is a thin **Next.js 15 App Router** + **React 19** + **TypeScript** + **Tailwind CSS** client. All compliance logic and authorization live on the backend.

---

## Design System & Accessibility

Per the VayuX brief, tokens are defined in [`tailwind.config.ts`](../../frontend/tailwind.config.ts) and [`src/app/globals.css`](../../frontend/src/app/globals.css):
- **Primary Navy:** `#1A3A6B` (`navy-600`)
- **Accent Saffron/Orange:** `#F2A33A` (`saffron-400`)
- **Typography:** `Carlito` (with `Calibri`, `Liberation Sans`, `system-ui` fallbacks)
- **Accessibility:** Keyboard skip-link (`Skip to main content`), visible `#F2A33A` `:focus-visible` outlines, `aria-current="page"`, semantic tables, `Escape` closes drawers, responsive mobile drawer nav (`AppShell.tsx`).
- **i18n-ready:** All UI labels live in [`src/i18n/en.json`](../../frontend/src/i18n/en.json) accessed via `t("section.key")`.
- **Security headers:** Configured in [`next.config.ts`](../../frontend/next.config.ts) (`X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy`, `Permissions-Policy`, `poweredByHeader: false`).

---

## Routes & Key Components

| Route | File | Features |
|---|---|---|
| `/login` | `src/app/login/page.tsx` | Queries `/v1/auth/status`: shows **first-time bootstrap form** (empty fields with placeholders — zero demo pre-fills) when `bootstrapped=false`, or local email/password sign-in when `true`. |
| `/` | `src/app/page.tsx` | `PostureRing` SVG score gauge, 8 metric cards, per-framework progress bars, recent audit events, "Re-evaluate controls" button (`editor+`). |
| `/findings` | `src/app/findings/page.tsx` | Search + status/severity/framework filters; clicking a row opens `FindingDrawer.tsx` (reason, remediation, assistive AI explain banner, owner assignment & triage notes, citations, evidence snapshots with SHA-256, status history, re-check button). |
| `/controls` | `src/app/controls/page.tsx` | Synced read-only control catalog (deterministic rule JSON + citations + remediation) and **AI Control Mapping Assistant** panel (PII auto-redacted, always notes human confirmation required). |
| `/plugins` | `src/app/plugins/page.tsx` | Configured connections (Test health, Collect & evaluate, Rotate secret modal, Pause/Resume toggle, Delete), **Sync & prune plugins** button (`admin`), `load_errors` banner, installed catalog (zero-plugin guidance when empty), **dynamic `SchemaConfigForm.tsx`** generated directly from `manifest.config_schema`, and recent `job_runs` table. |
| `/evidence` | `src/app/evidence/page.tsx` | Two tabs: immutable collected evidence (with `supersedes prior` badge, normalized & redacted raw JSON) and manual evidence (real multipart file upload up to 10 MiB or doc reference, authenticated SHA-256 download). |
| `/exports` | `src/app/exports/page.tsx` | One-click CSV and JSON generation, SHA-256 display, authenticated blob download (`downloadWithAuth`). |
| `/settings` | `src/app/settings/page.tsx` | Local user CRUD (`admin`: create, role dropdown, activate/deactivate), change password (revokes prior JWT), DB-backed **BYOK AI configuration** form (`admin`), empty-by-default **Indian PII redaction tester**, and filterable append-only audit log. |
| Error / 404 | `error.tsx`, `not-found.tsx` | Branded error boundary and 404 page. |

---

## Auth & API Client Pattern

- [`src/lib/auth-context.tsx`](../../frontend/src/lib/auth-context.tsx): Stores Bearer token in `localStorage` (`sampati_token`) alongside the `HttpOnly` cookie set by the API; calls `/v1/auth/me` on mount and redirects unauthenticated visitors to `/login`.
- [`src/lib/api-client.ts`](../../frontend/src/lib/api-client.ts): Thin typed wrapper around `fetch` using `credentials: "include"`, automatic `Authorization` header, and FormData handling (omits `Content-Type` header so the browser sets multipart boundary).
- **UI role checks (`hasRole(...)`) are UX convenience only** — the backend enforces every permission.

### Regenerating OpenAPI Types

Whenever backend DTOs or routes change:

```bash
make gen-api
```

This exports `docs/openapi.json` from FastAPI and regenerates `frontend/src/lib/openapi.generated.d.ts` via `openapi-typescript`.

*(Note: `api-client.ts` currently imports hand-aligned interfaces from `openapi.types.ts`; migrating directly onto `paths` in `openapi.generated.d.ts` is tracked in `07`.)*

---

## Linting, Typechecking & E2E

- `npm run lint` — ESLint 9 flat config (`eslint.config.mjs`, `--max-warnings 0`).
- `npm run typecheck` — `tsc --noEmit` (strict mode).
- `npm run build` — production Next.js standalone build (11 static prerendered pages).
- `npm run test:e2e` — Playwright test in `tests/e2e/vertical-slice.spec.ts` (requires running stack + fixture plugins installed).
