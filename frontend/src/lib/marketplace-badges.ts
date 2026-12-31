import type { MarketplaceListing, MarketplaceVersionEntry } from "./openapi.types.ts";

export type BadgeTone = "verified" | "warning" | "danger" | "neutral";

export interface MarketplaceBadge {
  id:
    | "reviewed"
    | "unreviewed"
    | "revoked"
    | "commit_pinned"
    | "checksum_pinned"
    | "unsigned"
    | "updated";
  label: string;
  tone: BadgeTone;
  criteria: string;
}

export interface PublisherStatus {
  verified: boolean;
  label: string | null;
  criteria: string;
  url: string | null;
}

export interface InstallWarningInfo {
  required: boolean;
  isReviewed: boolean;
  isUnsigned: boolean;
  reason: string;
}

const COMMIT_SHA_RE = /^[0-9a-f]{40}$/;
const SHA256_RE = /^[0-9a-f]{64}$/;
const ISO_TS_RE =
  /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.\d{1,9})?(?:Z|([+-])(\d{2}):(\d{2}))$/;

function parseIsoTimestamp(raw?: string | null): Date | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  const match = ISO_TS_RE.exec(trimmed);
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const hour = Number(match[4]);
  const minute = Number(match[5]);
  const second = Number(match[6]);
  if (month < 1 || month > 12 || day < 1 || day > 31) return null;
  if (hour > 23 || minute > 59 || second > 59) return null;
  if (match[8] !== undefined) {
    const offHour = Number(match[8]);
    const offMin = Number(match[9]);
    if (offHour > 23 || offMin > 59) return null;
  }
  const check = new Date(Date.UTC(year, month - 1, day));
  if (
    check.getUTCFullYear() !== year ||
    check.getUTCMonth() !== month - 1 ||
    check.getUTCDate() !== day
  ) {
    return null;
  }
  const parsed = new Date(trimmed);
  return Number.isNaN(parsed.getTime()) ? null : parsed;
}

export function safeHttpsUrl(raw?: string | null): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "https:" ? parsed.toString() : null;
  } catch {
    return null;
  }
}

// Team/role strings are not a named reviewer; they never earn a badge.
const GENERIC_REVIEWERS = new Set([
  "maintainer",
  "maintainers",
  "maintainer-team",
  "maintainer team",
  "sampati maintainers",
  "vayux",
  "vayux systems",
  "vayux systems llp",
  "admin",
  "system",
]);

export function isNamedReviewer(reviewer?: string | null): boolean {
  const trimmed = reviewer?.trim();
  return (
    Boolean(trimmed) &&
    !trimmed!.toLowerCase().includes("maintainer") &&
    !GENERIC_REVIEWERS.has(trimmed!.toLowerCase())
  );
}

function hasCompleteReview(version: MarketplaceVersionEntry | null): boolean {
  if (!version || version.verification.status !== "verified") return false;
  const reviewedAt = version.verification.reviewed_at?.trim();
  if (!isNamedReviewer(version.verification.reviewed_by) || !reviewedAt) return false;
  return parseIsoTimestamp(reviewedAt) !== null;
}

export function isReleaseReviewed(
  listing: MarketplaceListing,
  version: MarketplaceVersionEntry | null
): boolean {
  return (
    hasCompleteReview(version) &&
    version !== null &&
    listing.latest_verified_version === version.version
  );
}

export function requiresInstallWarning(
  listing: MarketplaceListing,
  version: MarketplaceVersionEntry | null
): InstallWarningInfo {
  if (!version || version.verification.status === "revoked") {
    return {
      required: false,
      isReviewed: false,
      isUnsigned: true,
      reason: "Release is unavailable or revoked.",
    };
  }
  const reviewed = isReleaseReviewed(listing, version);
  return {
    // A verified release installs without the unreviewed warning. Registry
    // v1 has no signature metadata yet; that limit is stated in the
    // "what verified means" note where users install, not as a warning.
    required: !reviewed,
    isReviewed: reviewed,
    isUnsigned: true,
    reason: reviewed
      ? "Maintainer-reviewed release (unsigned: no cryptographic signature metadata in registry v1 yet)."
      : "Unreviewed and unsigned community submission awaiting complete maintainer review.",
  };
}

export function derivePublisherStatus(
  listing: MarketplaceListing,
  _version: MarketplaceVersionEntry | null,
  translate: (key: string) => string
): PublisherStatus {
  const url = safeHttpsUrl(listing.author.url);
  return {
    verified: false,
    label: null,
    criteria:
      translate("marketplaceBadges.publisherCriteria"),
    url,
  };
}

export function deriveQualityBadges(
  listing: MarketplaceListing,
  version: MarketplaceVersionEntry | null,
  translate: (key: string) => string
): MarketplaceBadge[] {
  const badges: MarketplaceBadge[] = [];
  if (!version) {
    return [
      {
        id: "unreviewed",
        label: translate("marketplaceBadges.noReleaseLabel"),
        tone: "warning",
        criteria: translate("marketplaceBadges.noReleaseCriteria"),
      },
    ];
  }

  if (version.verification.status === "revoked") {
    badges.push({
      id: "revoked",
      label: translate("marketplaceBadges.revokedLabel"),
      tone: "danger",
      criteria: translate("marketplaceBadges.revokedCriteria"),
    });
  } else if (isReleaseReviewed(listing, version)) {
    const reviewer = version.verification.reviewed_by!.trim();
    const reviewedAt = version.verification.reviewed_at!.trim();
    badges.push({
      id: "reviewed",
      label: translate("marketplaceBadges.reviewedLabel"),
      tone: "verified",
      criteria: translate("marketplaceBadges.reviewedCriteria").replace(/\{(reviewer|reviewedAt|version)\}/g, (_, name: string) => {
        const values: Record<string, string> = {
          reviewer: String(reviewer),
          reviewedAt: String(reviewedAt),
          version: String(version.version),
        };
        return values[name];
      }),
    });
  } else {
    badges.push({
      id: "unreviewed",
      label: translate("marketplaceBadges.unreviewedLabel"),
      tone: "warning",
      criteria:
        translate("marketplaceBadges.unreviewedCriteria"),
    });
  }

  if (COMMIT_SHA_RE.test(version.commit_sha)) {
    badges.push({
      id: "commit_pinned",
      label: translate("marketplaceBadges.commitPinnedLabel"),
      tone: "verified",
      criteria: translate("marketplaceBadges.commitPinnedCriteria"),
    });
  } else {
    badges.push({
      id: "commit_pinned",
      label: translate("marketplaceBadges.unpinnedCommitLabel"),
      tone: "warning",
      criteria: translate("marketplaceBadges.unpinnedCommitCriteria"),
    });
  }

  if (SHA256_RE.test(version.artifact_sha256) && SHA256_RE.test(version.manifest_sha256)) {
    badges.push({
      id: "checksum_pinned",
      label: translate("marketplaceBadges.checksumPinnedLabel"),
      tone: "verified",
      criteria: translate("marketplaceBadges.checksumPinnedCriteria"),
    });
  } else {
    badges.push({
      id: "checksum_pinned",
      label: translate("marketplaceBadges.missingChecksumLabel"),
      tone: "warning",
      criteria: translate("marketplaceBadges.missingChecksumCriteria"),
    });
  }

  const published = parseIsoTimestamp(version.published_at);
  if (published) {
    const day = published.toISOString().slice(0, 10);
    badges.push({
      id: "updated",
      label: translate("marketplaceBadges.updatedLabel").replace("{day}", () => String(day)),
      tone: "neutral",
      criteria: translate("marketplaceBadges.updatedCriteria").replace("{timestamp}", () => String(version.published_at)),
    });
  }

  return badges;
}
