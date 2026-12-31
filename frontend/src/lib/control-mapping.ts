// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Search and cross-framework grouping for synced controls.
//
// The v1 control schema has no explicit control-to-control crosswalk, so the
// only link between frameworks that comes from pack data is `requires`: the
// evidence type a control is evaluated against. Two controls that require the
// same evidence type are satisfied by collecting that evidence once. Nothing
// here knows about a specific framework or law.

import type { Control } from "./openapi.types";

/** Label used for controls whose pack declares no evidence requirement. */
export const NO_REQUIREMENT = "";

export interface FrameworkCount {
  framework: string;
  count: number;
}

export interface RequirementGroup {
  /** Evidence type from `requires`, or NO_REQUIREMENT. */
  requirement: string;
  /** Controls in this group, each listed once, in a stable order. */
  controls: Control[];
  /** Frameworks that map to this requirement, largest first. */
  frameworks: FrameworkCount[];
}

export interface MappingSummary {
  /** Distinct controls. A control listed under two requirements counts once. */
  controls: number;
  frameworks: number;
  /** Distinct evidence requirements, not counting NO_REQUIREMENT. */
  requirements: number;
  /** Requirements that at least two frameworks (among all synced controls) map to. */
  sharedRequirements: number;
  /** Distinct controls that sit under a shared requirement. */
  controlsOnSharedRequirements: number;
}

function normalize(text: string): string {
  return text.toLowerCase().replace(/[_-]+/g, " ").replace(/\s+/g, " ").trim();
}

/** Short identifying fields. A match here outranks a match in the long text. */
function headline(control: Control): string {
  return normalize(
    [
      control.control_id,
      control.title,
      control.category,
      control.framework,
      (control.requires ?? []).join(" "),
    ].join(" ")
  );
}

function body(control: Control): string {
  const citations = (control.citations ?? []).map((c) => `${c.source} ${c.clause}`).join(" ");
  return normalize(`${control.description} ${citations}`);
}

/**
 * Case-insensitive search. Every whitespace-separated term has to appear
 * somewhere in the control (ID, title, description, category, framework,
 * evidence requirement or citation). An empty query matches everything.
 *
 * Controls where all terms hit the ID, title, category, framework or evidence
 * requirement are returned first; ones that only match in the description or
 * citations follow. Within each tier the original order is kept.
 */
export function searchControls(controls: Control[], query: string): Control[] {
  const terms = normalize(query).split(" ").filter(Boolean);
  if (terms.length === 0) return controls;
  const strong: Control[] = [];
  const weak: Control[] = [];
  for (const control of controls) {
    const head = headline(control);
    if (terms.every((term) => head.includes(term))) {
      strong.push(control);
      continue;
    }
    const text = `${head} ${body(control)}`;
    if (terms.every((term) => text.includes(term))) weak.push(control);
  }
  return strong.concat(weak);
}

function compareControls(a: Control, b: Control): number {
  return (
    a.framework.localeCompare(b.framework) ||
    a.control_id.localeCompare(b.control_id, undefined, { numeric: true })
  );
}

function countFrameworks(controls: Control[]): FrameworkCount[] {
  const counts = new Map<string, number>();
  for (const control of controls) {
    counts.set(control.framework, (counts.get(control.framework) ?? 0) + 1);
  }
  return Array.from(counts, ([framework, count]) => ({ framework, count })).sort(
    (a, b) => b.count - a.count || a.framework.localeCompare(b.framework)
  );
}

/**
 * Groups controls by evidence requirement. Groups that more frameworks map to
 * come first, then larger groups. A control with several requirements appears
 * in each of those groups, so never add up group sizes to get a total: use
 * summarizeMapping for that.
 */
export function groupByRequirement(controls: Control[]): RequirementGroup[] {
  const byRequirement = new Map<string, Map<string, Control>>();
  for (const control of controls) {
    const requirements = new Set(
      (control.requires ?? []).map((r) => r.trim()).filter(Boolean)
    );
    if (requirements.size === 0) requirements.add(NO_REQUIREMENT);
    for (const requirement of requirements) {
      let bucket = byRequirement.get(requirement);
      if (!bucket) {
        bucket = new Map();
        byRequirement.set(requirement, bucket);
      }
      bucket.set(control.id, control);
    }
  }

  const groups: RequirementGroup[] = Array.from(byRequirement, ([requirement, bucket]) => {
    const members = Array.from(bucket.values()).sort(compareControls);
    return { requirement, controls: members, frameworks: countFrameworks(members) };
  });

  return groups.sort((a, b) => {
    if ((a.requirement === NO_REQUIREMENT) !== (b.requirement === NO_REQUIREMENT)) {
      return a.requirement === NO_REQUIREMENT ? 1 : -1;
    }
    return (
      b.frameworks.length - a.frameworks.length ||
      b.controls.length - a.controls.length ||
      a.requirement.localeCompare(b.requirement)
    );
  });
}

/**
 * Totals for a set of controls where nothing is counted twice.
 *
 * `universe` is the full set of synced controls and decides whether a
 * requirement is shared. Without it, filtering down to one framework would
 * report nothing as shared even though other frameworks use the same evidence.
 */
export function summarizeMapping(controls: Control[], universe: Control[] = controls): MappingSummary {
  const groups = groupByRequirement(controls);
  const named = groups.filter((g) => g.requirement !== NO_REQUIREMENT);
  const sharedNames = new Set(
    groupByRequirement(universe)
      .filter((g) => g.requirement !== NO_REQUIREMENT && g.frameworks.length > 1)
      .map((g) => g.requirement)
  );
  const shared = named.filter((g) => sharedNames.has(g.requirement));
  const onShared = new Set<string>();
  for (const group of shared) {
    for (const control of group.controls) onShared.add(control.id);
  }
  return {
    controls: new Set(controls.map((c) => c.id)).size,
    frameworks: new Set(controls.map((c) => c.framework)).size,
    requirements: named.length,
    sharedRequirements: shared.length,
    controlsOnSharedRequirements: onShared.size,
  };
}

/**
 * Other frameworks that share an evidence requirement with this control,
 * with how many of their controls rely on it. Empty when nothing is shared.
 */
export function mappedFrameworks(
  control: Control,
  groups: RequirementGroup[]
): Array<{ requirement: string; frameworks: FrameworkCount[] }> {
  const wanted = new Set((control.requires ?? []).map((r) => r.trim()).filter(Boolean));
  return groups
    .filter((g) => wanted.has(g.requirement))
    .map((g) => ({
      requirement: g.requirement,
      frameworks: g.frameworks.filter((f) => f.framework !== control.framework),
    }))
    .filter((entry) => entry.frameworks.length > 0);
}

/** `data_inventory` -> `Data inventory`; the caller supplies the translated fallback. */
export function requirementLabel(requirement: string, noRequirementLabel: string): string {
  if (requirement === NO_REQUIREMENT) return noRequirementLabel;
  const words = requirement.replace(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** Requirement coverage as reported by GET /v1/controls/summary. */
export interface RequirementCoverageLike {
  requirement: string;
  control_count: number;
  frameworks: FrameworkCount[];
}

/**
 * Same answer as mappedFrameworks, but from server-side requirement
 * coverage instead of every synced control, so the controls page never
 * has to download the whole catalogue to draw its badges.
 */
export function mappedFrameworksFromCoverage(
  control: Control,
  coverage: RequirementCoverageLike[]
): Array<{ requirement: string; frameworks: FrameworkCount[] }> {
  const wanted = new Set((control.requires ?? []).map((r) => r.trim()).filter(Boolean));
  return coverage
    .filter((g) => wanted.has(g.requirement))
    .map((g) => ({
      requirement: g.requirement,
      frameworks: g.frameworks.filter((f) => f.framework !== control.framework),
    }))
    .filter((entry) => entry.frameworks.length > 0);
}
