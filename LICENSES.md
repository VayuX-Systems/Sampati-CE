# License Summary

Sampati uses a dual-license structure that reflects its architecture.

## Dashboard & Core (AGPL-3.0)

The dashboard, plugin host, verification engine, and core packages are licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)**.

**What this means:**
- You may use, modify, and distribute the software
- If you run a modified version as a network service (SaaS), you must offer the source code to users
- You cannot create a closed-source derivative and offer it as a hosted service
- Full license text: [LICENSE](LICENSE)

**Files covered:** `dashboard/`, `plugins/` (plugins bundled with the project), `deploy/`, root-level scripts

## sampati-sdk (MIT)

The plugin SDK — the library you use to write plugins — is licensed under the **MIT License**.

**What this means:**
- You may use it in any project, including proprietary plugins
- You can build a plugin for your internal systems and never publish it
- No copyleft reaches into your plugin code
- Full license text: [sampati-sdk/LICENSE](sampati-sdk/LICENSE)

**Files covered:** `sampati-sdk/`

## Why Two Licenses?

The architecture separates the dashboard (a network service) from plugins (separate processes that speak a protocol).

- The dashboard's copyleft protects the platform itself — nobody can fork Sampati into a closed SaaS
- The SDK's permissive license protects plugin authors — a company can write a plugin for their private infrastructure without legal risk
- The process boundary keeps them clean: plugins are not "linked works" under AGPL

## Third-Party Licenses

This distribution includes no third-party runtime dependencies. All code is standard library only. If dependencies are added in the funded build, they will be documented here with their licenses.

## Contributing

By contributing to this repository, you agree to the [Contributor License Agreement](CONTRIBUTOR_LICENSE_AGREEMENT.md) and the Developer Certificate of Origin (DCO). All commits must be signed off with `Signed-off-by: Name <email>`.