// Run with: npm run test:unit
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, it } from "node:test";

const read = (path: string) =>
  readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");

describe("brand identity in the dashboard", () => {
  it("uses the Monolith mark, not a generic shield, where the logo belongs", () => {
    const shell = read("src/components/AppShell.tsx");
    const login = read("src/app/login/page.tsx");
    for (const [name, source] of [
      ["AppShell", shell],
      ["login", login],
    ] as const) {
      assert.ok(!source.includes("ShieldCheck"), `${name} still shows a generic shield`);
      assert.ok(source.includes("BrandMark"), `${name} does not use the Monolith mark`);
    }
    // Sidebar, mobile header and loading state in the shell; login header.
    assert.equal(shell.match(/<BrandMark/g)?.length, 3);
    assert.equal(login.match(/<BrandMark/g)?.length, 1);
    // Loading surface flips with the theme; ink panels use the paper tone.
    assert.ok(shell.includes('tone="auto"'));
  });

  it("mark geometry matches the shipped logo asset, seal included", () => {
    const mark = read("src/components/BrandMark.tsx");
    const logo = read("../docs/brand/logo.svg");
    for (const fragment of ["M86 34 H34 V60 H86 V86 H46", "#C8102E", "#FAFAF7", "#101014"]) {
      assert.ok(mark.includes(fragment), `BrandMark missing ${fragment}`);
      assert.ok(logo.includes(fragment), `logo.svg missing ${fragment}`);
    }
  });

  it("loads Carlito instead of only naming it", () => {
    const layout = read("src/app/layout.tsx");
    assert.ok(layout.includes('@fontsource/carlito/400.css'));
    assert.ok(layout.includes('@fontsource/carlito/700.css'));
    const pkg = JSON.parse(read("package.json"));
    assert.ok(pkg.dependencies["@fontsource/carlito"], "Carlito package not a dependency");
    assert.ok(read("tailwind.config.ts").includes('"Carlito"'));
  });

  it("ink scale has real depth for hover/active states", () => {
    const config = read("tailwind.config.ts");
    const scale = [...config.matchAll(/^\s+(50|100|200|300|400|500|600|700|800|900|950): "(#[0-9A-F]{6})"/gm)]
      .slice(0, 11)
      .map((m) => m[2]);
    assert.equal(scale.length, 11);
    assert.equal(new Set(scale).size, 11, `ink steps must all differ: ${scale.join(", ")}`);
    assert.ok(scale.includes("#101014"), "Ink anchor missing");
  });

  it("demo surfaces and login chips stay on-palette and plain-spoken", () => {
    for (const path of ["src/components/DemoBanner.tsx", "src/components/AppShell.tsx"]) {
      assert.ok(!read(path).includes("violet"), `${path} still uses off-palette violet`);
    }
    const login = read("src/app/login/page.tsx");
    assert.ok(!login.includes("AES-256-GCM"), "login still shows engineer jargon");
    const catalogue = JSON.parse(read("src/i18n/en.json"));
    assert.ok(!/SQLite|WAL|Argon2/.test(catalogue.auth.embeddedStorage));
    assert.equal(catalogue.auth.encryptedAtRest, "Encrypted at rest");
  });
});
