# 05 — Frontend Architecture (`frontend/`)

The dashboard is built with **Next.js 15 App Router**, **React 19**, **TypeScript**, and **Tailwind CSS** using VayuX brand tokens (`#1A3A6B`, `#F2A33A`, `Carlito`).

## Key Characteristics

- **API Client ([`src/lib/api-client.ts`](../../frontend/src/lib/api-client.ts)):** Typed wrapper calling `/v1/*` routes with `Authorization: Bearer` + `credentials: "include"`, surfacing backend `{"detail": "..."}` errors.
- **OpenAPI Type Sync:** Run `make gen-api` from repo root to export `docs/openapi.json` from Rust (`sampati-ce export-openapi`) and regenerate `src/lib/openapi.generated.d.ts` via `openapi-typescript`.
- **Schema-Driven Forms ([`SchemaConfigForm.tsx`](../../frontend/src/components/SchemaConfigForm.tsx)):** Renders plugin connection forms dynamically from `PluginManifest.config_schema` — zero per-plugin React code needed.
- **i18n Strings ([`src/i18n/en.json`](../../frontend/src/i18n/en.json)):** Externalized labels and messages across all 7 routes (`/`, `/login`, `/findings`, `/controls`, `/plugins`, `/evidence`, `/exports`, `/settings`).
- **Quality Gates:**
  ```bash
  cd frontend
  npm run lint        # ESLint --max-warnings 0
  npm run typecheck   # tsc --noEmit
  npm run build       # Production Next.js build
  ```
