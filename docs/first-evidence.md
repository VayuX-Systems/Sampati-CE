# First evidence: from fresh install to a real passing control

A fresh install ships eight compliance packs (986 controls) and no
platform connector. This page states honestly how each control gets
evidence, so nothing is silently impossible to pass.

## The three routes

1. **Bundled local-system collector** (no marketplace install). From the
   overview setup checklist, *Run bundled local collector* collects real
   facts detected on the host Sampati runs on: hostname, OS and kernel,
   firewall state, clock synchronisation, automatic OS updates, disk
   encryption (LUKS/device-mapper mount) and local journal presence.
   Every record carries its detection basis.
   - Scope is **this single host**. It can pass host-level controls such
     as clock synchronisation (ISO/IEC 27001 A.8.17), a managed firewall
     (CIS 4.4/4.5) and device encryption (CIS 3.6) when those are
     actually detected. It never claims fleet- or enterprise-wide
     coverage (for example it does not set `hardware_inventory_current`).
   - **Undetected is not false.** If a fact cannot be seen from where
     Sampati runs (common in a container), the field is omitted and the
     control stays **unknown (unevaluated), never failing**. An explicit
     "disabled" setting that is detected is reported as false and can
     fail the control — that is a real finding.
   - In Docker, mount the host read-only and set
     `SAMPATI_LOCAL_COLLECTOR_ROOT` to the mount point so the collector
     reads host facts instead of container facts.
2. **Manual evidence** (attested). 313 of the 986 bundled controls accept
   a document a person attests to: policies, registers, records and
   reports. Upload under **Evidence → Manual evidence**, set an
   expiry/review date, and complete any attestation fields the form
   asks for. The control passes on attestation until the evidence
   expires, then returns to **unknown** for renewal — expiry is not a
   failure. Attested evidence is labelled as attested; Sampati does not
   independently verify the document's contents.
3. **Platform connectors** (collected). The remaining automated controls
   need evidence from the system that owns it: identity from your IdP
   (Google Workspace, Microsoft Entra ID, Okta), vulnerabilities from
   your scanner (Nessus, Qualys, OpenVAS, Trivy), endpoints from your
   MDM/EDR (Intune, Jamf, CrowdStrike), logs from your SIEM, and so on.
   The setup checklist names the specific connector each evidence type
   needs, ordered by how many controls in your chosen framework it
   unlocks, and every control page shows exactly which evidence type is
   missing, which fields it must contain, and what provides it
   (`GET /v1/controls/{id}/evidence-guidance`,
   `GET /v1/setup/first-evidence?framework=...`).

## Which controls need what

| Evidence type | Route |
|---|---|
| `endpoint_config`, `network_config`, `encryption_config` | Bundled collector (this host); MDM/EDR, firewall/cloud or KMS connector for the whole estate |
| `logging_config`, `log_config` | Bundled collector for this host's time sync; SIEM/log connector for central logging |
| `security_config` | Cloud posture (CSPM) connector or manual report; bundled collector for this host's NTP/logging facts |
| `asset_inventory` | MDM/CMDB connector or manual register; bundled collector inventories this host only |
| `identity_config`, `access_control_config` | IdP connector (Google Workspace, Microsoft Entra ID, Okta) |
| `access_review` | IdP connector or signed access-review record |
| `vulnerability_scan` | Scanner connector (Nessus, Qualys, OpenVAS, Trivy) |
| `backup_config`, `backup_report` | Backup platform connector or dated backup/restore-test report |
| `security_policy`, `training_record`, `hr_record`, `audit_report`, `audit_record`, `physical_security_record`, and every `*_register` / `*_record` / `*_notice` / `*_schedule` | Manual upload (attested, with expiry) |
| `threat_intelligence` | Threat-intel feed connector or dated review note |
| Anything else a pack requires | A connector declaring that type in `provides_evidence_types`, or manual upload where the control accepts it — the control page names the route either way |

## Enterprise Edition

No bundled Community Edition control requires the Enterprise Edition to
pass. EE adds multi-client/firm workflows, the auditor portal,
multi-user roles/SSO and the 60+ framework packs (see
[pricing.md](pricing.md)); the controls in the eight bundled CE packs
are evaluated the same way in CE. If a control is unknown in CE, the
reason is missing evidence — named on the control — not a paywall.

## Unknown is not failing

A control with no evidence, stale evidence, expired manual evidence, or
evidence that does not contain the required fields is **unknown**
(unevaluated). Only evidence that was evaluated and did not satisfy the
rule is **fail**. The dashboard, findings and exports keep that
distinction, and the guidance on each control says what evidence would
change an unknown result.
