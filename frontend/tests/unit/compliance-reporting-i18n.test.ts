import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import ts from "typescript";
import { translateWith } from "../../src/i18n/locale.ts";

const catalogueText = readFileSync(new URL("../../src/i18n/en.json", import.meta.url), "utf8");
const catalogue = JSON.parse(catalogueText);
const translate = (path: string) => translateWith({ en: catalogue }, "en", path);
const files = [
  "app/page.tsx",
  "app/controls/page.tsx",
  "app/findings/page.tsx",
  "app/evidence/page.tsx",
  "app/exports/page.tsx",
  "components/FindingDrawer.tsx",
  "components/CopyChip.tsx",
  "components/PostureRing.tsx",
];
const sources = new Map(files.map((file) => {
  const text = readFileSync(new URL(`../../src/${file}`, import.meta.url), "utf8");
  return [file, ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX)];
}));

// Evaluate the component's actual expression, so the tests detect unsafe
// replacement strings or a second pass over user-supplied placeholder text.
function message(file: string, key: string, variables: Record<string, unknown>): string {
  const source = sources.get(file)!;
  const expressions: ts.CallExpression[] = [];
  function visit(node: ts.Node) {
    if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)) {
      const receiver = node.expression.expression;
      if (
        node.expression.name.text === "replace" &&
        ts.isCallExpression(receiver) && receiver.expression.getText(source) === "t" &&
        ts.isStringLiteral(receiver.arguments[0]) && receiver.arguments[0].text === key
      ) {
        expressions.push(node);
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  assert.equal(expressions.length, 1, `expected one production expression for ${file}: ${key}`);
  const script = ts.transpileModule(`(${expressions[0].getText(source)})`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022 },
  }).outputText;
  return runInNewContext(script, { t: translate, Date, ...variables });
}

test("compliance and reporting catalogue keys are unique and references resolve", () => {
  const json = ts.parseJsonText("en.json", catalogueText);
  function unique(node: ts.Node) {
    if (ts.isObjectLiteralExpression(node)) {
      const names = node.properties.map((property) => property.name!.getText(json));
      assert.equal(new Set(names).size, names.length, "duplicate catalogue property");
    }
    ts.forEachChild(node, unique);
  }
  unique(json);
  for (const source of sources.values()) {
    function visit(node: ts.Node) {
      if (ts.isCallExpression(node) && node.expression.getText(source) === "t" && ts.isStringLiteral(node.arguments[0])) {
        assert.notEqual(translate(node.arguments[0].text), "", node.arguments[0].text);
      }
      ts.forEachChild(node, visit);
    }
    visit(source);
  }
});

const unusual = "$&$1$`$' {count} {rows} {checksum} {framework} <value>";

test("overview and export notices preserve filenames, checksums and row plurals", () => {
  for (const file of ["app/page.tsx", "app/exports/page.tsx"]) {
    for (const count of [0, 1, 2]) {
      const record = { row_count: count, checksum: "abcdef0123456789" };
      assert.equal(
        message(file, "exports.downloadNotice", { filename: unusual, record }),
        `Downloaded ${unusual} (${count} ${count === 1 ? "row" : "rows"} · SHA-256: abcdef012345...)`,
      );
    }
  }
});

test("download and export labels preserve dynamic names and technical formats", () => {
  assert.equal(
    message("app/exports/page.tsx", "exports.downloadedFileNotice", { filename: unusual, exp: { checksum: "abcdef0123456789" } }),
    `Downloaded ${unusual} (SHA-256: abcdef012345...)`,
  );
  assert.equal(
    message("app/page.tsx", "overview.exportFailed", { framework: unusual, format: "pdf" }),
    `Failed to export ${unusual} PDF`,
  );
  assert.equal(message("app/page.tsx", "overview.exportPdfLabel", { fw: { framework: unusual } }), `Export ${unusual} audit report as PDF`);
  assert.equal(message("app/page.tsx", "overview.exportCsvLabel", { fw: { framework: unusual } }), `Export ${unusual} audit report as CSV`);
});

test("framework chart descriptions preserve counts and do not reprocess framework names", () => {
  const framework = unusual + " {pass} {fail} {total}";
  const fw = { framework, pass_count: 1, fail_count: 2, partial_count: 3, unknown_count: 4, control_count: 10 };
  assert.equal(
    message("app/page.tsx", "overview.frameworkBreakdown", { fw }),
    `${framework} control breakdown: 1 pass, 2 fail, 3 partial, 4 unknown out of 10 controls`,
  );
});

test("finding row accessibility labels preserve backend titles and resource identifiers", () => {
  const f = { control_id: unusual, control_title: "{resource} $&", resource_id: "{title} $1" };
  assert.equal(
    message("app/findings/page.tsx", "findings.viewDetailsLabel", { f }),
    `View details for ${f.control_id} ${f.control_title} on ${f.resource_id}`,
  );
  assert.equal(message("app/findings/page.tsx", "findings.countLabel", { total: 2 }), "2 findings");
});

test("evidence upload and download notices preserve filenames and control identifiers", () => {
  const controlId = "{filename} $&";
  assert.equal(
    message("app/evidence/page.tsx", "evidence.uploadedNotice", { uploadedName: unusual, controlId }),
    `Uploaded '${unusual}' (SHA-256 verified) and re-evaluated ${controlId}.`,
  );
  assert.equal(
    message("app/evidence/page.tsx", "evidence.recordedNotice", { controlId }),
    `Recorded manual evidence for ${controlId} and re-evaluated control.`,
  );
  assert.equal(message("app/evidence/page.tsx", "evidence.downloadLabel", { m: { original_filename: unusual } }), `Download ${unusual}`);
  assert.equal(message("app/evidence/page.tsx", "evidence.downloadLabel", { m: { original_filename: null, title: unusual } }), `Download ${unusual}`);
});

test("recheck notices retain existing time formatting, status casing and punctuation", () => {
  const refreshed = { last_seen: "2026-12-31T10:00:00Z", status: "partial" };
  assert.equal(
    message("components/FindingDrawer.tsx", "findings.recheckNotice", { refreshed }),
    `Deterministic check completed at ${new Date(refreshed.last_seen).toLocaleTimeString()} — current status: PARTIAL.`,
  );
  assert.equal(message("components/FindingDrawer.tsx", "findings.initialStatus", { h: { new_status: "unknown" } }), "INITIAL: UNKNOWN");
});

type Element = { type: unknown; props: Record<string, unknown> & { children: Element[] } };

function copyChip(copied: boolean, fail = false) {
  const writes: string[] = [];
  const states: boolean[] = [];
  const timers: Array<{ callback: () => void; delay: number }> = [];
  const react = {
    Fragment: "fragment",
    createElement: (type: unknown, props: Record<string, unknown> | null, ...children: unknown[]) => ({ type, props: { ...props, children } }),
    useState: () => [copied, (next: boolean) => states.push(next)],
  };
  const output = ts.transpileModule(sources.get("components/CopyChip.tsx")!.text, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.React, esModuleInterop: true },
  }).outputText;
  const exports: Record<string, unknown> = {};
  runInNewContext(output, {
    exports,
    require: (name: string) => {
      if (name === "react") return react;
      if (name === "@/i18n") return { t: translate };
      if (name === "lucide-react") return { Check: "check", Copy: "copy" };
      throw new Error(`Unexpected import ${name}`);
    },
    navigator: { clipboard: { writeText: async (value: string) => { if (fail) throw new Error("unavailable"); writes.push(value); } } },
    setTimeout: (callback: () => void, delay: number) => timers.push({ callback, delay }),
  });
  const render = exports.CopyChip as (props: { value: string; prefix?: string; display?: string }) => Element;
  return { render, writes, states, timers };
}

test("clipboard labels preserve prefix differences, tooltip text and live announcements", () => {
  for (const prefix of [undefined, "sha256:", "$&{value}:"]) {
    const before = copyChip(false).render({ value: unusual, prefix, display: "short" });
    const [button, live] = before.props.children;
    assert.equal(button.props["aria-label"], `Copy ${prefix ?? ""}${unusual}`);
    assert.equal(button.props.title, `Copy ${unusual}`);
    assert.equal(live.props.children[0], "");
    const after = copyChip(true).render({ value: unusual, prefix });
    assert.equal(after.props.children[0].props["aria-label"], `Copied ${unusual}`);
    assert.equal(after.props.children[0].props.title, `Copy ${unusual}`);
    assert.equal(after.props.children[1].props.children[0], "Copied to clipboard");
  }
});

test("clipboard interaction copies the original payload and preserves success and failure behavior", async () => {
  for (const fail of [false, true]) {
    const chip = copyChip(false, fail);
    const button = chip.render({ value: unusual, prefix: "sha256:", display: "short" }).props.children[0];
    let stopped = false;
    await (button.props.onClick as (event: { stopPropagation: () => void }) => Promise<void>)({ stopPropagation: () => { stopped = true; } });
    assert.equal(stopped, true);
    assert.deepEqual(chip.writes, fail ? [] : [unusual]);
    assert.deepEqual(chip.states, fail ? [] : [true]);
    assert.equal(chip.timers.length, fail ? 0 : 1);
    if (!fail) {
      assert.equal(chip.timers[0].delay, 1500);
      chip.timers[0].callback();
      assert.deepEqual(chip.states, [true, false]);
    }
  }
});
