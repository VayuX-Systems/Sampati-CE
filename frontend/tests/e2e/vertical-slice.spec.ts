import { expect, test } from "@playwright/test";

test("community edition vertical slice: bootstrap -> plugin -> collect -> finding -> export", async ({
  page,
}) => {
  await page.goto("/login");
  await expect(page.getByText("Sampati")).toBeVisible();

  // If instance is freshly unbootstrapped, run first-time setup
  const orgInput = page.locator("#orgName");
  if (await orgInput.isVisible()) {
    await orgInput.fill("E2E Test Org");
    await page.locator("#fullName").fill("E2E Admin");
    await page.locator("#email").fill("e2e-admin@example.in");
    await page.locator("#password").fill("E2eStrongPassword!2026");
    await page.getByRole("button", { name: "Create workspace" }).click();
  }

  await expect(page.getByRole("heading", { name: "Compliance Overview" })).toBeVisible();

  // Connect reference platform plugin via manifest-driven form
  await page.getByRole("link", { name: "Plugins" }).click();
  await expect(page.getByRole("heading", { name: "Plugins" })).toBeVisible();
  await page.getByRole("button", { name: "Connect plugin" }).first().click();
  await page.locator("#cfg-org_slug").fill("e2e-co");
  await page.locator("#cfg-api_token").fill("tok_e2e_secret_123456");
  await page.getByRole("button", { name: "Save connection" }).click();

  await page.getByRole("button", { name: "Collect & evaluate" }).first().click();
  await expect(page.getByText(/Collection succeeded/)).toBeVisible();

  // Verify findings render
  await page.getByRole("link", { name: "Findings" }).click();
  await expect(page.getByText("REF-001").first()).toBeVisible();

  // Trigger JSON export
  await page.getByRole("link", { name: "Exports" }).click();
  await page.getByRole("button", { name: "Export JSON" }).click();
  await expect(page.getByText("json").first()).toBeVisible();
});
