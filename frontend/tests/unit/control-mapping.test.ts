// Run with: npm run test:unit
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, it } from "node:test";

import {
  NO_REQUIREMENT,
  groupByRequirement,
  mappedFrameworks,
  mappedFrameworksFromCoverage,
  requirementLabel,
  searchControls,
  summarizeMapping,
} from "../../src/lib/control-mapping.ts";
import type { Control } from "../../src/lib/openapi.types.ts";

function control(partial: Partial<Control> & Pick<Control, "id" | "framework">): Control {
  return {
    plugin_id: "test.pack",
    control_id: partial.id,
    framework_version: "1",
    title: "",
    description: "",
    category: "",
    severity: "medium",
    requires: [],
    max_evidence_age_hours: 24,
    rule: { engine: "manual" },
    manual_evidence: null,
    citations: [],
    remediation: "",
    owner_role_hint: "admin",
    ...partial,
  };
}

// Framework names are made up on purpose: the logic must not depend on any real one.
const controls: Control[] = [
  control({
    id: "A-1",
    framework: "Alpha",
    title: "Personal data inventory is maintained",
    category: "data-mapping",
    requires: ["data_inventory"],
    citations: [{ source: "Alpha Act", clause: "Section 8(4)" }],
  }),
  control({
    id: "A-2",
    framework: "Alpha",
    title: "Breach register kept",
    requires: ["incident_register"],
  }),
  control({
    id: "B-1",
    framework: "Beta",
    title: "Records of processing",
    description: "Keep a record of processing activities.",
    requires: ["data_inventory"],
  }),
  control({
    id: "B-2",
    framework: "Beta",
    title: "Asset list covers data stores",
    requires: ["data_inventory", "asset_inventory"],
  }),
  control({ id: "C-1", framework: "Gamma", title: "Clock sync", requires: ["time_config"] }),
  control({ id: "C-2", framework: "Gamma", title: "Board oversight", requires: [] }),
];

describe("searchControls", () => {
  it("returns everything for an empty or blank query", () => {
    assert.equal(searchControls(controls, "").length, controls.length);
    assert.equal(searchControls(controls, "   ").length, controls.length);
  });

  it("matches control ID, title and description case-insensitively", () => {
    assert.deepEqual(searchControls(controls, "b-1").map((c) => c.id), ["B-1"]);
    assert.deepEqual(searchControls(controls, "BREACH").map((c) => c.id), ["A-2"]);
    assert.deepEqual(searchControls(controls, "processing activities").map((c) => c.id), ["B-1"]);
  });

  it("matches evidence requirement, category, framework and citation", () => {
    assert.deepEqual(
      searchControls(controls, "data inventory").map((c) => c.id),
      ["A-1", "B-1", "B-2"]
    );
    assert.deepEqual(searchControls(controls, "data_inventory").map((c) => c.id), ["A-1", "B-1", "B-2"]);
    assert.deepEqual(searchControls(controls, "data-mapping").map((c) => c.id), ["A-1"]);
    assert.deepEqual(searchControls(controls, "gamma").map((c) => c.id), ["C-1", "C-2"]);
    assert.deepEqual(searchControls(controls, "section 8(4)").map((c) => c.id), ["A-1"]);
  });

  it("puts ID, title and requirement matches ahead of description-only matches", () => {
    const list = [
      control({ id: "X-1", framework: "Alpha", title: "Clock sync", description: "See also breach register." }),
      control({ id: "X-2", framework: "Alpha", title: "Breach register kept" }),
      control({ id: "X-3", framework: "Alpha", title: "Vendor list", description: "breach register cross-ref" }),
    ];
    assert.deepEqual(searchControls(list, "breach register").map((c) => c.id), ["X-2", "X-1", "X-3"]);
  });

  it("requires every term to match", () => {
    assert.deepEqual(searchControls(controls, "beta asset").map((c) => c.id), ["B-2"]);
    assert.deepEqual(searchControls(controls, "beta breach"), []);
  });
});

describe("groupByRequirement", () => {
  const groups = groupByRequirement(controls);

  it("lists each requirement once, most widely shared first", () => {
    assert.deepEqual(
      groups.map((g) => g.requirement),
      ["data_inventory", "asset_inventory", "incident_register", "time_config", NO_REQUIREMENT]
    );
  });

  it("reports the frameworks mapped to a requirement with per-framework counts", () => {
    const shared = groups[0];
    assert.deepEqual(shared.frameworks, [
      { framework: "Beta", count: 2 },
      { framework: "Alpha", count: 1 },
    ]);
    assert.deepEqual(shared.controls.map((c) => c.id), ["A-1", "B-1", "B-2"]);
  });

  it("keeps controls without a requirement in their own last group", () => {
    const last = groups[groups.length - 1];
    assert.equal(last.requirement, NO_REQUIREMENT);
    assert.deepEqual(last.controls.map((c) => c.id), ["C-2"]);
  });

  it("does not list a control twice when its requirement is repeated", () => {
    const dup = control({ id: "D-1", framework: "Delta", requires: ["x", "x", " x "] });
    const [only] = groupByRequirement([dup]);
    assert.equal(only.controls.length, 1);
    assert.deepEqual(only.frameworks, [{ framework: "Delta", count: 1 }]);
  });
});

describe("summarizeMapping", () => {
  it("counts a control once even when it sits under two requirements", () => {
    const groups = groupByRequirement(controls);
    const naiveTotal = groups.reduce((sum, g) => sum + g.controls.length, 0);
    assert.equal(naiveTotal, 7); // B-2 appears under two requirements
    const summary = summarizeMapping(controls);
    assert.equal(summary.controls, 6);
  });

  it("reports frameworks, requirements and how many are shared", () => {
    assert.deepEqual(summarizeMapping(controls), {
      controls: 6,
      frameworks: 3,
      requirements: 4,
      sharedRequirements: 1,
      controlsOnSharedRequirements: 3,
    });
  });

  it("still reports a requirement as shared when filtered down to one framework", () => {
    const alphaOnly = controls.filter((c) => c.framework === "Alpha");
    assert.equal(summarizeMapping(alphaOnly).sharedRequirements, 0);
    assert.deepEqual(summarizeMapping(alphaOnly, controls), {
      controls: 2,
      frameworks: 1,
      requirements: 2,
      sharedRequirements: 1,
      controlsOnSharedRequirements: 1,
    });
  });

  it("handles an empty list", () => {
    assert.deepEqual(summarizeMapping([]), {
      controls: 0,
      frameworks: 0,
      requirements: 0,
      sharedRequirements: 0,
      controlsOnSharedRequirements: 0,
    });
  });
});

describe("mappedFrameworks", () => {
  const groups = groupByRequirement(controls);

  it("lists the other frameworks sharing a control's evidence requirement", () => {
    assert.deepEqual(mappedFrameworks(controls[0], groups), [
      { requirement: "data_inventory", frameworks: [{ framework: "Beta", count: 2 }] },
    ]);
  });

  it("is empty when no other framework shares the requirement", () => {
    assert.deepEqual(mappedFrameworks(controls[4], groups), []);
    assert.deepEqual(mappedFrameworks(controls[5], groups), []);
  });
});

describe("requirementLabel", () => {
  const fallback = JSON.parse(
    readFileSync(new URL("../../src/i18n/en.json", import.meta.url), "utf8"),
  ).controls.noEvidenceRequirement;

  it("turns an evidence type into a readable label", () => {
    assert.equal(requirementLabel("data_inventory", fallback), "Data inventory");
    assert.equal(requirementLabel(NO_REQUIREMENT, fallback), "No evidence requirement declared");
  });

  it("uses the supplied fallback literally without changing evidence type labels", () => {
    const translated = "$& {requirement} fallback";
    assert.equal(requirementLabel(NO_REQUIREMENT, translated), translated);
    assert.equal(requirementLabel("data_inventory", translated), "Data inventory");
  });
});

describe("mappedFrameworksFromCoverage", () => {
  it("matches mappedFrameworks using server coverage instead of all controls", () => {
    const groups = groupByRequirement(controls);
    const coverage = groups.map((g) => ({
      requirement: g.requirement,
      control_count: g.controls.length,
      frameworks: g.frameworks,
    }));
    for (const c of controls) {
      assert.deepEqual(
        mappedFrameworksFromCoverage(c, coverage),
        mappedFrameworks(c, groups)
      );
    }
  });
});
