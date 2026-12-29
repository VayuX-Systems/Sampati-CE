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
      "--vayux-navy: #1a3a6b",
      "--vayux-orange: #f2a33a",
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
