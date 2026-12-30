// Run with: npm run test:unit
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, it } from "node:test";

const globals = readFileSync(
  new URL("../../src/app/globals.css", import.meta.url),
  "utf8",
);

describe("design tokens", () => {
  it("defines brand and semantic tokens for light theme", () => {
    for (const token of [
      "--vayux-navy: #101014",
      "--vayux-orange: #c8102e",
      "--surface-bg",
      "--surface-card",
      "--text-primary",
      "--focus-ring",
      "--radius-card",
      "--space-page",
    ]) {
      assert.ok(globals.includes(token), `missing token ${token}`);
    }
  });

  it("defines a dark theme without removing legacy variables", () => {
    assert.ok(globals.includes("prefers-color-scheme: dark"));
    assert.ok(globals.includes('[data-theme="dark"]'));
    assert.ok(globals.includes("--border-subtle"));
  });
});
