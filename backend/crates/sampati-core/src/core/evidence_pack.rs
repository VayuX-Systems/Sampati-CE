// SPDX-License-Identifier: AGPL-3.0-or-later
//! Tamper-evident evidence packs (issue #51).
//!
//! A pack is a set of artefacts plus a manifest. The manifest records the
//! SHA-256 of every artefact and the framework clauses each artefact is
//! mapped to, and is signed with HMAC-SHA256 using an instance key.
//! Anyone holding the artefacts, the manifest and the verification key can
//! re-check the pack offline, without Sampati running.
//!
//! Honest limits: HMAC is a shared-secret signature. It proves the pack
//! was produced by a holder of the instance key and has not changed since;
//! it does not give public-key non-repudiation, and `generated_at` is the
//! instance clock, not an RFC 3161 trusted timestamp. See
//! `docs/evidence-packs.md`.

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const EVIDENCE_PACK_FORMAT_VERSION: u32 = 1;

/// One artefact going into a pack, with the framework clauses it evidences
/// (for example `DPDP s.8(5)` or `ISO 27001 A.5.15`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackArtefact {
    pub path: String,
    pub content: Vec<u8>,
    pub framework_clauses: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub path: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub framework_clauses: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidencePackManifest {
    pub format_version: u32,
    /// RFC 3339 timestamp from the generating instance's clock.
    pub generated_at: String,
    pub entries: Vec<ManifestEntry>,
    /// SHA-256 of the canonical manifest body (see `canonical_body`).
    pub manifest_sha256: String,
    /// `hmac-sha256=<hex>` over the canonical manifest body.
    pub signature: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn validate_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.starts_with('/') || path.contains("..") || path.contains('\\') {
        return Err(format!("invalid artefact path: {path:?}"));
    }
    Ok(())
}

/// Canonical bytes that are hashed and signed. Entries are sorted by path
/// before this is built, so the same pack always produces the same body.
fn canonical_body(generated_at: &str, entries: &[ManifestEntry]) -> Result<Vec<u8>, String> {
    let body = serde_json::json!({
        "format_version": EVIDENCE_PACK_FORMAT_VERSION,
        "generated_at": generated_at,
        "entries": entries,
    });
    serde_json::to_vec(&body).map_err(|e| e.to_string())
}

fn sign(signing_key: &[u8], body: &[u8]) -> Result<String, String> {
    if signing_key.is_empty() {
        return Err("signing key must not be empty".into());
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(signing_key).map_err(|e| e.to_string())?;
    mac.update(body);
    Ok(format!(
        "hmac-sha256={}",
        hex::encode(mac.finalize().into_bytes())
    ))
}

/// Build a signed manifest over `artefacts`.
pub fn build_manifest(
    artefacts: &[PackArtefact],
    generated_at: &str,
    signing_key: &[u8],
) -> Result<EvidencePackManifest, String> {
    if artefacts.is_empty() {
        return Err("evidence pack must contain at least one artefact".into());
    }
    let mut entries: Vec<ManifestEntry> = Vec::with_capacity(artefacts.len());
    for artefact in artefacts {
        validate_path(&artefact.path)?;
        if entries.iter().any(|e| e.path == artefact.path) {
            return Err(format!("duplicate artefact path: {}", artefact.path));
        }
        let mut clauses = artefact.framework_clauses.clone();
        clauses.sort();
        clauses.dedup();
        entries.push(ManifestEntry {
            path: artefact.path.clone(),
            sha256: sha256_hex(&artefact.content),
            size_bytes: artefact.content.len() as u64,
            framework_clauses: clauses,
        });
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let body = canonical_body(generated_at, &entries)?;
    Ok(EvidencePackManifest {
        format_version: EVIDENCE_PACK_FORMAT_VERSION,
        generated_at: generated_at.to_string(),
        entries,
        manifest_sha256: sha256_hex(&body),
        signature: sign(signing_key, &body)?,
    })
}

/// Re-check artefact hashes against the manifest. Needs no key, so anyone
/// can run it; it detects tampering but not a forged manifest.
pub fn verify_hashes(
    manifest: &EvidencePackManifest,
    artefacts: &[PackArtefact],
) -> Result<(), String> {
    if manifest.format_version != EVIDENCE_PACK_FORMAT_VERSION {
        return Err(format!(
            "unsupported evidence pack format version {}",
            manifest.format_version
        ));
    }
    if artefacts.len() != manifest.entries.len() {
        return Err(format!(
            "artefact count {} does not match manifest count {}",
            artefacts.len(),
            manifest.entries.len()
        ));
    }
    for entry in &manifest.entries {
        let artefact = artefacts
            .iter()
            .find(|a| a.path == entry.path)
            .ok_or_else(|| format!("missing artefact: {}", entry.path))?;
        if artefact.content.len() as u64 != entry.size_bytes
            || sha256_hex(&artefact.content) != entry.sha256
        {
            return Err(format!("artefact failed verification: {}", entry.path));
        }
    }
    Ok(())
}

/// Full verification: artefact hashes, manifest hash and signature.
pub fn verify_manifest(
    manifest: &EvidencePackManifest,
    artefacts: &[PackArtefact],
    signing_key: &[u8],
) -> Result<(), String> {
    verify_hashes(manifest, artefacts)?;
    let body = canonical_body(&manifest.generated_at, &manifest.entries)?;
    if sha256_hex(&body) != manifest.manifest_sha256 {
        return Err("manifest hash mismatch: manifest was modified".into());
    }
    if sign(signing_key, &body)? != manifest.signature {
        return Err("manifest signature mismatch".into());
    }
    Ok(())
}
