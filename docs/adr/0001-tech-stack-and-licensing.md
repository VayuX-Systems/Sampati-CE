# ADR-0001: Rust + JavaScript/TypeScript Architecture & Open-Core Licensing

- **Status:** Accepted
- **Date:** 2026-12-26
- **Deciders:** Engineering Lead, VayuX Systems LLP

## Context

Compliance infrastructure benefits from a single lightweight, fast, memory-safe binary for core orchestration and deterministic policy evaluation, paired with the ubiquity of JavaScript/TypeScript for the interactive web dashboard and community plugin authoring. At the same time, clean licensing separation must protect community-hosted freedoms without forcing copyleft terms onto external plugins.

## Decision

1. **Core engine & API (`sampati/backend/`, Rust):** Built in Rust using `axum`, `tokio`, `rusqlite` (bundled SQLite in WAL mode), `aes-gcm`, `argon2`, and `jsonschema`. Compiles to a single fast `sampati-ce` binary with predictable low memory footprint and embedded local-first persistence.
2. **Dashboard & community plugin ecosystem (JavaScript/TypeScript + Rust):**
   - Web dashboard (`sampati/frontend/`): Next.js 15 App Router, React 19, TypeScript, Tailwind CSS.
   - Plugin authoring (`sampati-sdk`): Official dual SDK in TypeScript/Node (`@sampati/sdk`) and Rust (`sampati-sdk`), communicating with `sampati-ce` strictly over the frozen v1 stdin/stdout JSON subprocess protocol.
3. **Open-core repo boundary:**
   - `VayuX-Systems/sampati-plugin-sdk` (**MIT**): Schemas, TypeScript & Rust SDKs, contract validator, security audit CLI, and pinned community marketplace registry.
   - `VayuX-Systems/Sampati-CE` (`sampati-ce`, **GNU AGPL-3.0-or-later**): Rust core engine, `/v1` API, Tokio worker, embedded SQLite schema, and Next.js dashboard.
   - `sampati-enterprise` (**Proprietary Commercial License — private**): Connects via `AppExtensionHooks` without modifying CE copyleft code.

## Consequences

- Contributors only need Cargo + Node.js — zero external PostgreSQL or Redis infrastructure needed for local development or single-node production self-hosting.
- Community developers can ship plugins in JS/TS or Rust using the MIT SDK without AGPL-3.0-or-later extending across the subprocess IPC boundary.
