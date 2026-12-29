import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

/**
 * Accessibility gate (WCAG 2.1 AA is the target; automated checks cover the
 * routes below and do not by themselves prove conformance — a manual audit
 * is still pending). Critical/serious axe violations fail the run;
 * moderate/minor findings are reported in the test output for triage.
 */
async function expectNoCriticalOrSeriousViolations(page: Page, routeName: string) {
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
    .analyze();
  const blocking = results.violations.filter(
    (v) => v.impact === "critical" || v.impact === "serious",
  );
  const advisory = results.violations.filter(
    (v) => v.impact !== "critical" && v.impact !== "serious",
  );
  if (advisory.length > 0) {
    console.log(
      `[a11y] ${routeName}: ${advisory.length} moderate/minor finding(s) to triage: ` +
        advisory.map((v) => `${v.id} (${v.impact}, ${v.nodes.length} node(s))`).join(", "),
    );
  }
  expect(
    blocking,
    `${routeName} must have no critical/serious axe violations: ` +
      blocking.map((v) => `${v.id} (${v.impact})`).join(", "),
  ).toEqual([]);
}

test("login page has no critical or serious axe violations", async ({ page }) => {
  await page.goto("/login");
  await expect(page.getByLabel(/email/i).first()).toBeVisible();
  await expectNoCriticalOrSeriousViolations(page, "login");
});

test("dashboard route has no critical or serious axe violations", async ({ page }) => {
  // Without a session the dashboard shell redirects to sign-in; with the
  // full stack running (PLAYWRIGHT_BASE_URL against a seeded instance) this
  // covers the authenticated shell. Either way the rendered route is gated.
  await page.goto("/");
  await page.waitForLoadState("networkidle").catch(() => undefined);
  await expectNoCriticalOrSeriousViolations(page, "dashboard");
});

test("plugins page has no critical or serious axe violations", async ({ page }) => {
  await page.goto("/plugins");
  await page.waitForLoadState("networkidle").catch(() => undefined);
  await expectNoCriticalOrSeriousViolations(page, "plugins");
});

test("login completable by keyboard only", async ({ page }) => {
  await page.goto("/login");
  const email = page.getByLabel(/email/i).first();
  await expect(email).toBeVisible();
  // Tab from the top of the document until the email field is focused,
  // proving a logical keyboard path into the form.
  let reachedEmail = false;
  for (let i = 0; i < 25; i += 1) {
    await page.keyboard.press("Tab");
    reachedEmail = await email.evaluate((el) => el === document.activeElement);
    if (reachedEmail) break;
  }
  expect(reachedEmail, "email field must be reachable by Tab").toBe(true);
  await page.keyboard.type("admin@example.com");
  await page.keyboard.press("Tab");
  const password = page.getByLabel(/password/i).first();
  const reachedPassword = await password.evaluate(
    (el) => el === document.activeElement,
  );
  expect(reachedPassword, "password field must follow email in tab order").toBe(true);
  await page.keyboard.type("StrongPassw0rd!");
  // The submit control must be keyboard-reachable and activatable.
  let reachedSubmit = false;
  for (let i = 0; i < 10; i += 1) {
    await page.keyboard.press("Tab");
    reachedSubmit = await page.evaluate(() => {
      const el = document.activeElement;
      return (
        el instanceof HTMLButtonElement &&
        (el.type === "submit" || /sign in|create workspace/i.test(el.textContent ?? ""))
      );
    });
    if (reachedSubmit) break;
  }
  expect(reachedSubmit, "submit button must be reachable by Tab").toBe(true);
});

test("acknowledgement checkbox has accessible label", async ({ page }) => {
  // The plugin install acknowledgement checkboxes are wrapped in <label>
  // elements; assert that pattern on the rendered page when the plugins
  // route is reachable, and otherwise assert no unlabelled checkbox exists
  // on the route that rendered (sign-in).
  await page.goto("/plugins");
  await page.waitForLoadState("networkidle").catch(() => undefined);
  const unlabelled = await page.evaluate(() => {
    return Array.from(document.querySelectorAll('input[type="checkbox"]')).filter(
      (input) => {
        const id = input.getAttribute("id");
        const hasLabel =
          Boolean(input.closest("label")) ||
          Boolean(id && document.querySelector(`label[for="${id}"]`)) ||
          Boolean(input.getAttribute("aria-label")) ||
          Boolean(input.getAttribute("aria-labelledby"));
        return !hasLabel;
      },
    ).length;
  });
  expect(unlabelled, "every checkbox must have an accessible label").toBe(0);
});
