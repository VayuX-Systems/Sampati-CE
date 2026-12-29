# Signed, hashed, timestamped evidence packs

Status: core manifest/sign/verify logic landed (`core::evidence_pack`,
issue #51). Wiring it into the Exports API/UI is the remaining step; until
then this is a library capability, not a dashboard button.

## What a pack is

- Every artefact in the pack is listed in a manifest with its SHA-256,
  size, and the framework clauses it evidences (section-wise mapping).
- The manifest body (format version, generation timestamp, sorted
  entries) is hashed with SHA-256 and signed with HMAC-SHA256 using an
  instance key.
- Changing any artefact, the timestamp, or a clause mapping makes
  verification fail.

## Verifying a pack offline (no Sampati needed)

1. For each manifest entry, hash the artefact and compare:
   `sha256sum <file>` must equal the entry's `sha256`, and the file size
   must equal `size_bytes`.
2. That alone (`verify_hashes`) detects tampered artefacts. To also
   check the manifest itself was produced by the instance, recompute the
   HMAC-SHA256 of the canonical manifest body with the verification key
   shared by the instance owner and compare with `signature`
   (`verify_manifest` does both steps).

## What signing does and does not prove

- **Does prove:** the pack contents are unchanged since generation, and
  the manifest was produced by a holder of the instance key.
- **Does not prove:** public-key non-repudiation (HMAC is a shared
  secret — anyone with the key can sign), a trusted time (the timestamp
  is the instance clock, not an RFC 3161 timestamp authority), or legal
  compliance. Sampati provides evidence and readiness, not legal advice
  or certification.

A future step can add an asymmetric signature (for example Ed25519) and
an RFC 3161 timestamp so verification needs no shared secret.
