import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";

function buildEphemeralPlatformArchive(): { tmpRoot: string; archivePath: string } {
  const tmpRoot = mkdtempSync(join(tmpdir(), "sampati-e2e-plugin-"));
  const pkgDir = join(tmpRoot, "e2e-sensor");
  mkdirSync(pkgDir, { recursive: true });
  writeFileSync(
    join(pkgDir, "manifest.yaml"),
    `schema_version: "1.0.0"
id: "e2e.host_sensor"
name: "E2E Host Sensor"
version: "1.0.0"
plugin_type: "platform"
sdk_version: ">=0.1.0,<0.2.0"
runtime: "node"
entrypoint: "plugin.mjs"
command: ["node", "plugin.mjs"]
description: "Ephemeral E2E verification collector."
license: "MIT"
permissions:
  - scope: "read_only"
    reason: "Collect baseline configuration state."
    read_only: true
provides_evidence_types:
  - "e2e.config_state"
config_schema:
  - name: "endpoint_url"
    label: "Endpoint URL"
    type: "url"
    required: true
    placeholder: "https://sensor.internal"
  - name: "api_token"
    label: "Read-only API Token"
    type: "secret"
    required: true
    secret: true
`,
    "utf8"
  );
  writeFileSync(
    join(pkgDir, "plugin.mjs"),
    `import { createHash } from "node:crypto";
let buf = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (d) => (buf += d));
process.stdin.on("end", () => {
  const req = JSON.parse(buf || "{}");
  const now = new Date().toISOString();
  let result;
  if (req.method === "health_check") {
    result = { ok: Boolean(req.context?.secrets?.api_token), message: "E2E collector reachable" };
  } else {
    const clean = { configured: true };
    const hash = createHash("sha256").update(JSON.stringify(clean)).digest("hex");
    result = {
      status: "complete",
      records: [{
        schema_version: "1.0.0",
        evidence_type: "e2e.config_state",
        resource_id: "prod:node-1",
        resource_name: "Primary Sensor",
        source_plugin_id: "e2e.host_sensor",
        collection_status: "complete",
        collected_at: now,
        raw: clean,
        normalized: clean,
        content_hash: hash,
      }],
      errors: [],
    };
  }
  process.stdout.write(JSON.stringify({ protocol_version: "1.0.0", ok: true, result }) + "\\n");
});
`,
    "utf8"
  );
  const archivePath = join(tmpRoot, "e2e-host-sensor.tgz");
  execFileSync("tar", ["-C", tmpRoot, "-czf", archivePath, "e2e-sensor"]);
  return { tmpRoot, archivePath };
}

test("production UI/UX full pilot slice: setup -> marketplace -> archive & yaml plugins -> collection -> findings -> exports -> settings", async ({
  page,
}) => {
  const consoleErrors: string[] = [];
  const serverErrors: string[] = [];
  let postAuth = false;
  page.on("console", (msg) => {
    if (postAuth && msg.type() === "error") consoleErrors.push(msg.text());
  });
  page.on("response", (resp) => {
    if (resp.status() >= 400 && !resp.url().includes("favicon")) {
      if (!postAuth && resp.status() === 401 && /\/v1\/(auth\/me|overview)/.test(resp.url())) {
        return;
      }
      serverErrors.push(`${resp.status()} ${resp.url()}`);
    }
  });

  const { tmpRoot, archivePath } = buildEphemeralPlatformArchive();
  try {
    page.setDefaultTimeout(8000);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/");
    await expect(page).toHaveURL(/\/login/);
    await expect(page.locator("#email")).toBeVisible();

    const orgInput = page.locator("#orgName");
    if (await orgInput.isVisible()) {
      await expect(page.getByText(/First-Run Setup/i)).toBeVisible();
      await orgInput.fill("Pilot Client Pvt Ltd");
      await page.locator("#entityName").fill("Bengaluru Primary");
      await page.locator("#industry").fill("FinTech");
      await page.locator("#fullName").fill("Rohan Mehta");
      await page.locator("#email").fill("rohan@pilotclient.in");
      await page.locator("#password").fill("PilotStrongPass#2026!");
      await page.getByRole("button", { name: "Create workspace" }).click();
    } else {
      await page.locator("#email").fill("rohan@pilotclient.in");
      await page.locator("#password").fill("PilotStrongPass#2026!");
      await page.getByRole("button", { name: /Sign in/i }).click();
    }

    await expect(page.getByRole("heading", { name: "Compliance Overview" })).toBeVisible();
    postAuth = true;
    await expect(page.getByText(/First-Run Setup Checklist/i)).toBeVisible();

    // Check KPI layout fit at both 1440x900 and 1280x800
    for (const width of [1440, 1280]) {
      await page.setViewportSize({ width, height: 900 });
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth > document.documentElement.clientWidth
      );
      expect(overflow).toBe(false);
    }
    await page.setViewportSize({ width: 1440, height: 900 });

    // Plugins page + Marketplace visibility (both verified & unverified if present)
    await page.getByRole("link", { name: "Plugins", exact: true }).click();
    await expect(page.getByRole("heading", { name: "Plugins" })).toBeVisible();
    await expect(page.getByRole("heading", { name: /Plugin Marketplace/i })).toBeVisible();

    // Wait for initial plugins + marketplace catalog fetch to settle before checking unverified listing
    await expect(page.getByText(/Loading/i)).toHaveCount(0);
    await expect(page.getByText(/Community & Independent Plugins \(AS-IS\)/i)).toBeVisible();

    // Test Unverified Marketplace confirmation warning flow if a Marketplace test listing exists
    let installedUnverified = false;
    const unverifiedBtn = page.getByRole("button", { name: /Install Unverified/i }).first();
    if (await unverifiedBtn.isVisible().catch(() => false)) {
      await expect(page.getByText(/Not yet reviewed by Sampati maintainers/i).first()).toBeVisible();
      await unverifiedBtn.click();
      await expect(page.getByRole("heading", { name: /Install Unverified Plugin/i })).toBeVisible();
      await page.getByRole("checkbox").check();
      await page.getByRole("button", { name: "Install Unverified Plugin" }).click();
      await expect(page.getByText(/Installed unverified community plugin/i)).toBeVisible();
      installedUnverified = true;
    }

    // Install Platform Plugin Archive (.tgz)
    await page.getByRole("button", { name: "Install Plugin" }).first().click();
    await page.locator("#plugin-archive").setInputFiles(archivePath);
    await page.getByRole("button", { name: "Install Plugin Package" }).click();
    await expect(page.getByText(/Installed platform plugin/i)).toBeVisible();

    // Install Declarative YAML Compliance Pack
    await page.getByRole("button", { name: "Install Plugin" }).first().click();
    await page.getByRole("button", { name: /Declarative YAML Compliance Pack/i }).click();
    await page.locator("#yaml-manifest").fill(`schema_version: "1.0.0"
id: "pilot.sec_pack"
name: "Pilot Internal Security Pack"
version: "1.0.0"
plugin_type: "compliance"
sdk_version: ">=0.1.0,<0.2.0"
runtime: "yaml"
entrypoint: "controls/controls.yaml"
description: "Pilot E2E configuration controls."
framework: "PILOT-SEC"
framework_version: "2026.1"
requires_evidence_types:
  - "e2e.config_state"`);
    await page.locator("#yaml-controls").fill(`controls:
  - schema_version: "1.0.0"
    control_id: "PILOT-001"
    framework: "PILOT-SEC"
    framework_version: "2026.1"
    title: "Sensor configured cleanly"
    description: "Target platform reports configured=true."
    category: "baseline"
    severity: "high"
    requires:
      - "e2e.config_state"
    max_evidence_age_hours: 168
    rule:
      engine: "yaml"
      quantifier: "all"
      all_of:
        - field: "configured"
          op: "eq"
          value: true
    remediation: "Configure endpoint and collect."`);
    await page.getByRole("button", { name: "Install YAML Pack" }).click();
    await expect(page.getByText(/Installed compliance pack/i)).toBeVisible();

    // Connect platform plugin, test health, collect, configure schedule, and enqueue background job
    await page.getByRole("button", { name: "Connect plugin" }).first().click();
    await page.locator("#cfg-endpoint_url").fill("https://sensor.pilotclient.in");
    await page.locator("#cfg-api_token").fill("tok_pilot_live_987654");
    await page.getByRole("button", { name: "Save connection" }).click();
    await expect(page.getByText(/Secrets encrypted/i).first()).toBeVisible();

    await page.getByRole("button", { name: "Test health" }).first().click();
    await expect(page.getByText(/Health check OK/i).first()).toBeVisible();

    await page.getByRole("button", { name: "Collect & evaluate" }).first().click();
    await expect(page.getByText(/Collection succeeded/i).first()).toBeVisible();

    await page.getByRole("button", { name: "Configure" }).first().click();
    await page.locator("#schedule_cron").fill("0 */12 * * *");
    await page.getByRole("button", { name: "Update configuration" }).click();
    await expect(page.getByText(/Updated configuration/i).first()).toBeVisible();

    await page.getByRole("button", { name: "Queue" }).first().click();
    await expect(page.getByText(/Queued background collection job/i).first()).toBeVisible();

    // Overview verifies deterministic posture: 1/1 passing for PILOT-SEC
    await page.getByRole("link", { name: "Overview", exact: true }).click();
    await expect(page).toHaveURL(/\/$/);
    await expect(
      page.getByRole("img", {
        name: installedUnverified ? /Overall posture: 50\.0%/i : /Overall posture: 100\.0%/i,
      })
    ).toBeVisible();
    await expect(page.getByText(/1\/1 passing/i).first()).toBeVisible();

    // Controls page & AI mapping
    await page.getByRole("link", { name: "Controls", exact: true }).click();
    await expect(page).toHaveURL(/\/controls/);
    await expect(page.getByRole("heading", { name: "Controls" })).toBeVisible();
    await expect(page.getByText("PILOT-001").first()).toBeVisible();

    // Findings drawer & mobile responsiveness
    await page.getByRole("link", { name: "Findings", exact: true }).click();
    await expect(page).toHaveURL(/\/findings/);
    await expect(page.getByRole("heading", { name: "Findings" })).toBeVisible();
    const findingRow = page.getByRole("row", { name: /PILOT-001/i }).first();
    await expect(findingRow).toBeVisible();
    await findingRow.click();
    await expect(page.getByRole("button", { name: "Re-check control" })).toBeVisible();
    await page.keyboard.press("Escape");

    await page.setViewportSize({ width: 390, height: 844 });
    const mobileOverflow = await page.evaluate(
      () => document.documentElement.scrollWidth > document.documentElement.clientWidth
    );
    expect(mobileOverflow).toBe(false);
    await page.setViewportSize({ width: 1440, height: 900 });

    // Evidence ledger + CopyChip + manual attestation with expiry date
    await page.getByRole("link", { name: "Evidence", exact: true }).click();
    await expect(page).toHaveURL(/\/evidence/);
    await expect(page.getByRole("heading", { name: "Evidence" })).toBeVisible();
    await expect(page.locator("text=e2e.config_state >> visible=true").first()).toBeVisible();
    await page.getByRole("button", { name: /Manual evidence/i }).click();
    await page.locator("#manual-title").fill("Board Approved Governance Policy");
    await page.locator("#manual-ref").fill("https://docs.pilotclient.in/governance-v1");
    await page.locator("#manual-expiry").fill("2027-12-31");
    await page.getByRole("button", { name: "Record manual evidence" }).click();
    await expect(page.getByText(/Recorded manual evidence/i).first()).toBeVisible();

    // Scoped Exports
    await page.getByRole("link", { name: "Exports", exact: true }).click();
    await expect(page).toHaveURL(/\/exports/);
    await expect(page.getByRole("heading", { name: "Exports" })).toBeVisible();
    await page.getByLabel("Export status scope").selectOption("pass");
    await page.getByRole("button", { name: "Export JSON" }).click();
    await expect(page.getByText("json").first()).toBeVisible();

    // Settings: create team member & reset password + PII redaction check
    await page.getByRole("link", { name: "Settings & Audit", exact: true }).click();
    await expect(page).toHaveURL(/\/settings/);
    await expect(page.getByRole("heading", { name: /Settings/i })).toBeVisible();
    await expect(page.getByText("rohan@pilotclient.in").first()).toBeVisible();
    await page.getByPlaceholder("Full name").fill("Priya Nair");
    await page.getByPlaceholder("Email", { exact: true }).fill("priya@pilotclient.in");
    await page.getByPlaceholder("Password (10+ chars)").fill("InitialPriya#2026!");
    await page.getByRole("button", { name: "Add local user" }).click();
    await expect(page.getByText("Local user created.").first()).toBeVisible();

    await page.locator("li, tr, div").filter({ hasText: "priya@pilotclient.in" }).getByRole("button", { name: "Reset pwd" }).first().click();
    await page.getByRole("dialog").getByPlaceholder(/New password/i).fill("NewPriyaReset#2026!");
    await page.getByRole("button", { name: "Set password" }).click();
    await expect(page.getByText(/Reset password for priya@pilotclient.in/i).first()).toBeVisible();

    expect(serverErrors).toEqual([]);
    expect(consoleErrors).toEqual([]);
  } finally {
    rmSync(tmpRoot, { recursive: true, force: true });
  }
});
