// Run with: npm run test:unit
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, it } from "node:test";
import { translateWith } from "../../src/i18n/locale.ts";

import {
  derivePublisherStatus,
  deriveQualityBadges,
  isReleaseReviewed,
  requiresInstallWarning,
  safeHttpsUrl,
} from "../../src/lib/marketplace-badges.ts";
import type { MarketplaceListing, MarketplaceVersionEntry } from "../../src/lib/openapi.types.ts";

const catalogue = JSON.parse(readFileSync(new URL("../../src/i18n/en.json", import.meta.url), "utf8"));
const translate = (key: string) => translateWith({ en: catalogue }, "en", key);

function makeVersion(overrides: Partial<MarketplaceVersionEntry> = {}): MarketplaceVersionEntry {
  return {
    version: "1.0.0",
    commit_sha: "a".repeat(40),
    archive_url: "https://github.com/org/repo/releases/download/v1.0.0/plugin.tgz",
    artifact_sha256: "b".repeat(64),
    manifest_sha256: "c".repeat(64),
    sdk_version: ">=0.1.0,<0.2.0",
    runtime: "node",
    release_notes: "Initial release.",
    published_at: "2026-12-26T00:00:00Z",
    verification: {
      status: "verified",
      reviewed_by: "PragneshKumar S. Singh",
      reviewed_at: "2026-12-26T01:00:00Z",
      notes: "Reviewed.",
    },
    ...overrides,
  };
}

function makeListing(
  version: MarketplaceVersionEntry | null,
  overrides: Partial<MarketplaceListing> = {}
): MarketplaceListing {
  return {
    schema_version: "1.0.0",
    plugin_id: "vendor.sample",
    name: "Sample Plugin",
    description: "Collects sample config snapshots.",
    plugin_type: "platform",
    license: "MIT",
    repository: "https://github.com/org/repo",
    homepage: null,
    author: { name: "Vendor Security", url: "https://github.com/org" },
    latest_verified_version: version ? version.version : null,
    permissions: [],
    provides_evidence_types: ["vendor.config"],
    requires_evidence_types: [],
    framework: null,
    framework_version: null,
    versions: version ? [version] : [],
    ...overrides,
  };
}

describe("marketplace quality badges", () => {
  it("renders only registry-attested badges and hides unattested publisher and signature badges", () => {
    const version = makeVersion();
    const listing = makeListing(version);

    assert.equal(isReleaseReviewed(listing, version), true);

    const publisher = derivePublisherStatus(listing, version, translate);
    assert.equal(publisher.verified, false);
    assert.equal(publisher.label, null);
    assert.match(publisher.criteria, /does not attest publisher identity/i);
    assert.equal(publisher.url, "https://github.com/org");

    const badges = deriveQualityBadges(listing, version, translate);
    const byId = new Map(badges.map((b) => [b.id, b]));
    assert.equal(byId.get("reviewed")?.label, "Reviewed");
    assert.equal(byId.get("commit_pinned")?.label, "Commit pinned");
    assert.equal(byId.get("checksum_pinned")?.label, "SHA-256 pinned");
    assert.equal(byId.get("unsigned"), undefined);
    assert.equal(byId.get("updated")?.label, "Updated 2026-12-26");
  });

  it("requires install warning only for unreviewed releases, not verified or revoked", () => {
    const reviewed = makeVersion();
    const reviewedListing = makeListing(reviewed);
    const reviewedWarn = requiresInstallWarning(reviewedListing, reviewed);
    assert.equal(reviewedWarn.required, false);
    assert.equal(reviewedWarn.isReviewed, true);
    assert.equal(reviewedWarn.isUnsigned, true);

    const pending = makeVersion({
      verification: { status: "pending", reviewed_by: null, reviewed_at: null },
    });
    const pendingListing = makeListing(pending, { latest_verified_version: null });
    const pendingWarn = requiresInstallWarning(pendingListing, pending);
    assert.equal(pendingWarn.required, true);
    assert.equal(pendingWarn.isReviewed, false);
    assert.equal(pendingWarn.isUnsigned, true);

    const revoked = makeVersion({
      verification: { status: "revoked", reviewed_by: "maint", reviewed_at: "2026-12-26T01:00:00Z" },
    });
    assert.equal(requiresInstallWarning(makeListing(revoked), revoked).required, false);
    assert.equal(requiresInstallWarning(makeListing(null), null).required, false);
  });

  it("rejects self-claimed names, missing reviewer fields, invalid dates, and version mismatch", () => {
    const pending = makeVersion({
      verification: { status: "pending", reviewed_by: null, reviewed_at: null },
    });
    const pendingListing = makeListing(pending, {
      author: { name: "Official Verified Publisher", url: "javascript:alert(1)" },
      latest_verified_version: null,
    });
    assert.equal(isReleaseReviewed(pendingListing, pending), false);
    assert.equal(derivePublisherStatus(pendingListing, pending, translate).url, null);
    assert.ok(deriveQualityBadges(pendingListing, pending, translate).some((b) => b.id === "unreviewed"));

    const genericReviewer = makeVersion({
      verification: { status: "verified", reviewed_by: "maintainer-team", reviewed_at: "2026-12-26T01:00:00Z" },
    });
    assert.equal(isReleaseReviewed(makeListing(genericReviewer), genericReviewer), false);
    assert.equal(requiresInstallWarning(makeListing(genericReviewer), genericReviewer).required, true);

    const missingReviewer = makeVersion({
      verification: { status: "verified", reviewed_by: "", reviewed_at: "2026-12-26T01:00:00Z" },
    });
    assert.equal(isReleaseReviewed(makeListing(missingReviewer), missingReviewer), false);

    const badDate = makeVersion({
      verification: { status: "verified", reviewed_by: "maint", reviewed_at: "bad-date" },
    });
    assert.equal(isReleaseReviewed(makeListing(badDate), badDate), false);
    assert.ok(deriveQualityBadges(makeListing(badDate), badDate, translate).some((b) => b.id === "unreviewed"));

    const rolloverDate = makeVersion({
      published_at: "2026-02-31T00:00:00Z",
      verification: {
        status: "verified",
        reviewed_by: "maint",
        reviewed_at: "2026-02-31T00:00:00Z",
      },
    });
    assert.equal(isReleaseReviewed(makeListing(rolloverDate), rolloverDate), false);
    assert.ok(!deriveQualityBadges(makeListing(rolloverDate), rolloverDate, translate).some((b) => b.id === "updated"));

    const numericDate = makeVersion({
      verification: { status: "verified", reviewed_by: "maint", reviewed_at: "0" },
    });
    assert.equal(isReleaseReviewed(makeListing(numericDate), numericDate), false);

    const mismatchedVersion = makeVersion({ version: "1.1.0" });
    const mismatchedListing = makeListing(mismatchedVersion, {
      latest_verified_version: "1.0.0",
    });
    assert.equal(isReleaseReviewed(mismatchedListing, mismatchedVersion), false);
    assert.ok(
      deriveQualityBadges(mismatchedListing, mismatchedVersion, translate).some((b) => b.id === "unreviewed")
    );
  });

  it("flags revoked releases, unpinned commits, missing checksums, and no releases", () => {
    const revoked = makeVersion({
      commit_sha: "main",
      artifact_sha256: "short",
      verification: { status: "revoked", reviewed_by: "maint", reviewed_at: "2026-12-26T01:00:00Z" },
    });
    const listing = makeListing(revoked, { latest_verified_version: null });
    assert.equal(isReleaseReviewed(listing, revoked), false);
    const badges = deriveQualityBadges(listing, revoked, translate);
    assert.ok(badges.some((b) => b.id === "revoked" && b.tone === "danger"));
    assert.ok(badges.some((b) => b.label === "Unpinned commit" && b.tone === "warning"));
    assert.ok(badges.some((b) => b.label === "Missing checksum" && b.tone === "warning"));

    const empty = makeListing(null);
    assert.equal(deriveQualityBadges(empty, null, translate)[0].label, "No release");
  });

  it("only allows https publisher links", () => {
    assert.equal(safeHttpsUrl("http://example.com"), null);
    assert.equal(safeHttpsUrl("javascript:alert(1)"), null);
    assert.equal(
      safeHttpsUrl("https://github.com/VayuX-Systems"),
      "https://github.com/VayuX-Systems"
    );
  });

  it("localizes presentation without changing badge classification or publisher identity", () => {
    const cases = [
      null,
      makeVersion(),
      makeVersion({ verification: { status: "pending", reviewed_by: null, reviewed_at: null } }),
      makeVersion({ verification: { status: "revoked", reviewed_by: "maint", reviewed_at: "2026-12-26T01:00:00Z" } }),
      makeVersion({ commit_sha: "main", artifact_sha256: "short", manifest_sha256: "short" }),
    ];
    const localized = (key: string) => `localized:${translate(key)}`;
    for (const version of cases) {
      const listing = makeListing(version);
      const english = deriveQualityBadges(listing, version, translate);
      const translated = deriveQualityBadges(listing, version, localized);
      assert.deepEqual(translated.map(({ id, tone }) => ({ id, tone })), english.map(({ id, tone }) => ({ id, tone })));
      for (const badge of translated) {
        assert.ok(badge.label.startsWith("localized:"));
        assert.ok(badge.criteria.startsWith("localized:"));
      }
      const publisher = derivePublisherStatus(listing, version, localized);
      assert.equal(publisher.verified, false);
      assert.equal(publisher.label, null);
      assert.equal(publisher.url, derivePublisherStatus(listing, version, translate).url);
      assert.ok(publisher.criteria.startsWith("localized:"));
    }
  });

  it("preserves reviewer text literally without substituting placeholders from it", () => {
    const reviewer = "$&$1$`$' {reviewedAt} {timestamp}";
    const reviewedAt = "2026-12-26T01:00:00Z";
    const version = makeVersion({ verification: { status: "verified", reviewed_by: reviewer, reviewed_at: reviewedAt } });
    const badges = deriveQualityBadges(makeListing(version), version, translate);
    assert.equal(badges.find((badge) => badge.id === "reviewed")?.criteria, `Version 1.0.0 reviewed by ${reviewer} on ${reviewedAt}: permissions, evidence types and secret handling were checked at the pinned commit. See "What verified means" below.`);
    assert.equal(badges.find((badge) => badge.id === "updated")?.criteria, "Last published timestamp recorded in registry: 2026-12-26T00:00:00Z.");
  });
});
