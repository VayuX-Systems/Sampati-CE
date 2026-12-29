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

function hasCompleteReview(version: MarketplaceVersionEntry | null): boolean {
  if (!version || version.verification.status !== "verified") return false;
  const reviewer = version.verification.reviewed_by?.trim();
  const reviewedAt = version.verification.reviewed_at?.trim();
  if (!reviewer || !reviewedAt) return false;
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
    required: true,
    isReviewed: reviewed,
    isUnsigned: true,
    reason: reviewed
      ? "Maintainer-reviewed release, but unsigned (no cryptographic signature metadata in registry v1 yet)."
      : "Unreviewed and unsigned community submission awaiting complete maintainer review.",
  };
}

export function derivePublisherStatus(
  listing: MarketplaceListing,
  _version: MarketplaceVersionEntry | null
): PublisherStatus {
  const url = safeHttpsUrl(listing.author.url);
  return {
    verified: false,
    label: null,
    criteria:
      "Registry v1 does not attest publisher identity yet, so no publisher badge is shown. Review badges apply only to individual pinned releases.",
    url,
  };
}

export function deriveQualityBadges(
  listing: MarketplaceListing,
  version: MarketplaceVersionEntry | null
): MarketplaceBadge[] {
  const badges: MarketplaceBadge[] = [];
  if (!version) {
    return [
      {
        id: "unreviewed",
        label: "No release",
        tone: "warning",
        criteria: "No version entry is published in the registry for this plugin.",
      },
    ];
  }

  if (version.verification.status === "revoked") {
    badges.push({
      id: "revoked",
      label: "Revoked",
      tone: "danger",
      criteria: "Blocked by Sampati maintainers in the registry and cannot be installed.",
    });
  } else if (isReleaseReviewed(listing, version)) {
    const reviewer = version.verification.reviewed_by!.trim();
    const reviewedAt = version.verification.reviewed_at!.trim();
    badges.push({
      id: "reviewed",
      label: "Reviewed",
      tone: "verified",
      criteria: `Reviewed by ${reviewer} on ${reviewedAt} in the marketplace registry.`,
    });
  } else {
    badges.push({
      id: "unreviewed",
      label: "Unreviewed",
      tone: "warning",
      criteria:
        "Awaiting complete maintainer review (status verified, valid reviewed_by and reviewed_at, and matching latest_verified_version).",
    });
  }

  if (COMMIT_SHA_RE.test(version.commit_sha)) {
    badges.push({
      id: "commit_pinned",
      label: "Commit pinned",
      tone: "verified",
      criteria: "Registry pins a full 40-character lowercase Git commit SHA instead of a mutable branch.",
    });
  } else {
    badges.push({
      id: "commit_pinned",
      label: "Unpinned commit",
      tone: "warning",
      criteria: "Release commit_sha is not a valid 40-character lowercase Git commit SHA.",
    });
  }

  if (SHA256_RE.test(version.artifact_sha256) && SHA256_RE.test(version.manifest_sha256)) {
    badges.push({
      id: "checksum_pinned",
      label: "SHA-256 pinned",
      tone: "verified",
      criteria: "Registry records valid 64-character SHA-256 digests for both archive and manifest.",
    });
  } else {
    badges.push({
      id: "checksum_pinned",
      label: "Missing checksum",
      tone: "warning",
      criteria: "Registry entry is missing valid 64-character artifact_sha256 or manifest_sha256 digests.",
    });
  }

  const published = parseIsoTimestamp(version.published_at);
  if (published) {
    const day = published.toISOString().slice(0, 10);
    badges.push({
      id: "updated",
      label: `Updated ${day}`,
      tone: "neutral",
      criteria: `Last published timestamp recorded in registry: ${version.published_at}.`,
    });
  }

  return badges;
}
