# Sampati by VayuX: Prototype Plan (v0.1)

**Open-source compliance evidence automation for Indian technology companies**

Prepared by VayuX Systems LLP (DPIIT-recognised startup, Vadodara, Gujarat) for the Student Startup and Innovation Policy (SSIP 2.0) Prototype Grant, Navrachana University.
Contact: PragneshKumar S. Singh, Co-Founder & CTO, pragnesh.s@vayuxsystems.com

---

## 1. Summary

| Item | Detail |
|---|---|
| Product | Sampati by VayuX, a modular, open-source compliance evidence platform |
| What the grant builds | The v0.1 prototype: a dashboard core, 3 platform plugins (AWS, GitHub, Google Workspace) and 1 compliance plugin (DPDP safeguards) |
| Duration | Six months, January to June 2027, plus a December 2026 set-up buffer |
| Ask | ₹1,80,000 in two instalments, against progress |
| Success test | v0.1 runs on 3 pilots' test accounts, and a new plugin is added without changing the dashboard, by June 2027 |
| After v0.1 | Beta v1 in the second half of 2027, funded separately |

Sampati collects evidence from the platforms a company already uses, checks it with verification scripts, maps the findings to a framework's controls, and shows the result on a dashboard that auditors can read. Anyone can add a new platform or a new country's rules as a plugin, without changing the dashboard.

---

## 2. The problem

Technology companies must prove compliance to enterprise customers, auditors and regulators.

| Fact | Figure | Source |
|---|---|---|
| DPIIT-recognised startups in India (31 March 2026), many selling to enterprise buyers | 2.23 lakh+ | Ministry of Commerce and Industry |
| Maximum DPDP penalty for failing to keep reasonable security safeguards | ₹250 crore | PIB (DPDP Rules 2025) |
| CERT-In window to report a cyber incident | 6 hours | CERT-In Directions 2022 |

- **Global tools target other regimes.** Leading automation platforms focus on SOC 2, ISO 27001, HIPAA and GDPR. Indian technical obligations, such as CERT-In logging and incident reporting and DPDP security safeguards, need India-specific controls and evidence.
- **Small teams improvise.** They use spreadsheets, screenshots and one-off consultants, and have no continuous proof of compliance when an enterprise customer or auditor asks.

---

## 3. The solution: a modular platform

Sampati has three parts.

1. **Platform plugins** are scripts that fetch data from a platform. In v0.1: AWS, GitHub and Google Workspace. Anyone can add more.
2. **Compliance plugins** are scripts that map findings to a framework's controls. In v0.1: DPDP safeguards. Anyone can add ISO 27001, CERT-In or a local law.
3. **The dashboard** runs verification scripts that turn data into findings, and shows them with RBAC, SSO, data export and a read-only auditor portal.

**Our moat is modularity.**

- Anyone can build a new platform plugin or compliance plugin without changing the dashboard.
- Plugins carry local knowledge, so Sampati adapts to any platform and any country's rules.
- Open source (AGPL-3.0 Community Edition), self-hosted, or managed in India for teams without DevOps.
- The more plugins exist, the more useful Sampati becomes, and nobody has to wait for us to add them.

Examples of plugins that anyone can add later: platform plugins for Azure, Okta and Zoho; compliance plugins for ISO 27001, CERT-In, GDPR, HIPAA and any local law. Only AWS, GitHub, Google Workspace and DPDP safeguards are built in v0.1.

---

## 4. v0.1 scope

### 4.1 Deliverables

- [ ] Working dashboard with verification scripts
- [ ] 3 platform plugins: AWS, GitHub, Google Workspace
- [ ] 1 compliance plugin: DPDP safeguards
- [ ] RBAC, SSO, export and auditor portal, at prototype level
- [ ] Plugin guide and public repository

### 4.2 Not in this grant (roadmap)

- More compliance plugins (ISO 27001, CERT-In)
- DPDP notice and consent workflows
- Launch hardening

### 4.3 Technical approach (proposed)

- Versioned Python plugins and scripts behind a documented interface; web core on PostgreSQL.
- Per-pilot least-privilege credentials, encrypted at rest; read-only Google Workspace scopes.
- Open-source libraries may be used as ordinary dependencies. Sampati is built from scratch, not on top of an existing scanner.

### 4.4 What users will see (concept wireframe, sample data)

Overview: **12 / 18 controls passing**, **6 open findings**, 3 platform plugins, 1 compliance plugin. Menu: Overview, Findings, Plugins, Export, Auditor portal.

| Control (compliance plugin: DPDP safeguards) | Platform plugin | Status |
|---|---|---|
| Encryption at rest enabled | AWS | Pass |
| Multi-factor authentication for all users | Google Workspace | Gap |
| Code review required on the main branch | GitHub | Pass |
| Access logging enabled on data stores | AWS | Pass |
| At most 3 super admins, no dormant admins | Google Workspace | Gap |

Platform plugins fetch the data; verification scripts create findings; the compliance plugin maps them to controls.

---

## 5. Users and market

### 5.1 First users

- Indian software and SaaS startups that need ISO 27001 and DPDP evidence for enterprise buyers.
- Compliance and GRC consultancies, including CA/CS firms with a compliance practice, who serve them.

### 5.2 Bottom-up view (illustrative assumptions, to be tested in pilots)

| Step | Number | Basis |
|---|---|---|
| Enterprise-tech and SaaS startups | 8,100+ | Inc42 tracker, 2026 |
| Face enterprise security reviews | 2,000 | 25%, assumed |
| Paying customers | 100 | 5%, assumed |
| Revenue | ₹60 lakh a year | ₹60,000 a year each, assumed |

₹60 lakh a year is a Year 1 to 2 beachhead, before firm plans and privacy modules raise revenue per customer.

### 5.3 Top-down context

India eGRC market: USD 458.5M (2024) to USD 930.3M (2029), 15.2% CAGR (MarketsandMarkets). It is enterprise-led, so we do not use it as our target.

---

## 6. Where Sampati fits among existing tools

| Option | What it offers (public information) | What Sampati adds |
|---|---|---|
| Prowler (open-source scanner) | Security checks and a web app for AWS, GitHub, Google Workspace and more | A compliance-first platform with a plugin model anyone can extend, plus RBAC, SSO and an auditor portal. Scanners can sit inside plugins |
| CISO Assistant (open source) | GRC core with 200+ frameworks including India's DPDPA 2023, multi-level domains, RBAC and SSO | Automated verification through platform plugins; managed hosting in India |
| Comp AI (open core, AGPL-3.0) | Automated evidence for SOC 2, ISO 27001, HIPAA and GDPR; USD 34M Series A (Sept 2026) | Any framework or platform added as a plugin, starting with Indian ones |
| Scrut and Sprinto (Indian SaaS) | Commercial platforms; Scrut covers the DPDPA Act and 2025 Rules | Open code; target price about ₹60,000 a year, to be validated against commercial quotes |
| Privacy-operations tools | Notices, consent and data discovery | Not in the first release; on our roadmap |

We are pre-MVP and will not out-feature funded rivals, so we compete on openness: the plugin ecosystem, Indian regulatory know-how, auditor workflows and managed hosting in India. This is our assessment from public information.

---

## 7. Business model: open core, with limited services

| Edition | Contents |
|---|---|
| **Community Edition (free)** | AGPL-3.0 open source; dashboard and plugin interface; platform and compliance plugins; self-hosted |
| **Enterprise Edition (paid)** | Multi-entity workspace for firms; advanced SSO and RBAC; managed hosting in India with SLA support; priority plugin updates |
| **Services (pilots only)** | Onboarding for pilot customers, kept small to protect engineering time; feedback goes back into the product |

- Pricing is set from pilot feedback. Firm plans are priced per client entity, with a partner discount of 30 to 40 percent off direct pricing, so direct and partner prices stay close.
- Only the Enterprise features above are paid; the free edition stays useful on its own.
- Non-technical teams will not self-host. Pilots and paid plans run on VayuX-managed hosting in India; self-hosting stays optional for teams with DevOps.

---

## 8. Validation

### 8.1 Company readiness

- VayuX Systems LLP, incorporated 30 March 2026
- DPIIT-recognised startup
- Udyam-registered and GST-registered
- Registered office on the Navrachana campus
- Founders with SOC, forensics and CTF experience
- Early conversations with GRC consultants, CA/CS firms and software founders shaped this scope

### 8.2 Targets we will report against

- [ ] 10 structured interviews by January 2027
- [ ] 3 pilot letters of intent by January 2027
- [ ] Public repository live from January 2027
- [ ] 3 pilot organisations onboarded on test accounts by May 2027

Progress is shown to the SSIP committee at each instalment. Every target is something two founders and a few students can evidence by March 2027.

---

## 9. Plan: December 2026 to June 2027

**December 2026:** grant formalities and set-up, a built-in buffer. Development starts in January.

| Month | Focus | Deliverables |
|---|---|---|
| **M1: January 2027** | Foundation | Core and plugin interface; AWS plugin; first verification scripts; 10 interviews and 3 pilot LOIs; public repository live |
| **M2: February 2027** | Findings and first compliance plugin | Findings dashboard; GitHub plugin; DPDP safeguards compliance plugin; trademark filed. *Instalment 2 is released after the M2 review* |
| **M3: March 2027** | Access and review | Google Workspace plugin; RBAC and SSO; privacy review of the DPDP plugin |
| **M4: April 2027** | Auditor view and security | Export and auditor portal; security review of auth and tokens |
| **M5: May 2027** | Pilots | 3 pilots on test accounts; fixes from feedback; plugin guide and documentation |
| **M6: June 2027** | Release | v0.1 public release; a new plugin added without changing the dashboard; pilot report |

**Room to spare:** if a milestone slips, the December buffer absorbs it; if all goes well, we finish early.
**After v0.1:** Beta v1 in the second half of 2027, funded separately.

---

## 10. Team and way of working

- **PragneshKumar S. Singh, Co-Founder & CTO:** B.Tech CSE (Cyber Security), Parul University; 7-month cyber forensics attachment with CID Crime Gujarat Police; CTF architect at The Hackers Meetup (THM) Vadodara; leads architecture and engineering.
- **Second co-founder:** B.Tech CSE (Cyber Security), Parul University; SOC analyst experience; EC-Council EHE, CNSP, Azure AZ-900 and ISO 27001:2022 Associate certifications; co-lead of the THM Vadodara chapter; leads partnerships. Joins VayuX full-time from December 2026.
- **Students:** 2 to 3 Navrachana University students join from January 2027 as named contributors on tests, documentation and plugins.
- **How we build:** founders own the core, use AI-assisted development with human code review, and publish the code from day one.

---

## 11. Budget: ₹1,80,000, prototype expenses only

| Item | Amount (₹) | Basis (estimate) | Instalment |
|---|---|---|---|
| Cloud test and staging environments | 24,000 | About ₹4,000 per month × 6 months | 1 |
| AI development tools (2 seats) | 24,000 | About ₹2,000 per seat per month × 6 months | 1 |
| AI API credits for development | 18,000 | About ₹3,000 per month × 6 months | 1 |
| Test accounts and an SSO test provider | 15,000 | AWS, GitHub, Google Workspace and an identity provider | 1 |
| Trademark filing for "Sampati" | 20,000 | 2 classes: official fees plus attorney charges | 1 |
| Review of the DPDP plugin mappings | 30,000 | Fixed scope, privacy professional; quotation to be provided | 2 |
| Security review: auth, RBAC, SSO, tokens | 35,000 | Fixed scope, in April; quotation to be provided | 2 |
| Pilot hosting and support (prepaid) | 14,000 | 3 pilots, May to June | 2 |
| **Total** | **1,80,000** | | |

| Instalment | Amount | Covers |
|---|---|---|
| 1: on sanction | ₹1,01,000 | Tools, environments, accounts, trademark |
| 2: after M2 review | ₹79,000 | Reviews and pilot hosting |

No salaries, marketing, travel or devices. The split is to be confirmed with the SSIP cell. The trademark line shrinks if SSIP IP support covers it.

---

## 12. Risks and how we manage them

| Risk | How we manage it |
|---|---|
| Large v0.1 scope | v0.1 is a prototype: 3 platform plugins and 1 compliance plugin, with every module working at a basic level. Depth comes after pilots |
| Rules or timelines change | Compliance plugins hold the control mappings, so rules change without changing the core |
| Legal accuracy | A privacy professional reviews the DPDP plugin. Sampati supports evidence collection and is not legal advice |
| Capacity and exams | Founders own the core, use AI-assisted development with human review, and give students tests, docs and plugins outside exam weeks |
| Security of auth and tokens | Least-privilege access; pilots use test accounts only; fixed-scope security review of auth, RBAC, SSO and tokens in April |
| Plugin ecosystem does not take off | We build and document the first plugins ourselves, publish a plugin guide, and invite students and the THM community to add more |
| Funded rivals, existing scanners | We focus on modularity, India-specific plugins and auditor workflows, and may use open-source libraries as ordinary dependencies |

---

## 13. Impact and ask

**Outcomes by June 2027**

- Working v0.1: dashboard, 3 platform plugins, 1 compliance plugin
- 3 pilots on test accounts
- Plugin guide and public repository

**Why it matters**

- A modular open-source platform anyone can extend
- Hands-on work for Navrachana students
- A Gujarat-built open-source project

**Our ask:** ₹1.8 lakh, an SSIP 2.0 prototype grant, released in two instalments against progress.

---

## 14. Questions we expect

**Why build instead of using Prowler or CISO Assistant?**
Scanners and GRC tools solve parts of this. Sampati is a modular platform: platform plugins fetch data, compliance plugins map findings to frameworks, and the dashboard verifies, displays and shares them with auditors. Open-source libraries can be used inside plugins as ordinary dependencies. CISO Assistant lists DPDPA as a framework; Comp AI targets SOC 2, ISO 27001, HIPAA and GDPR.

**What stops a bigger rival from copying you?**
Our moat is modularity. Anyone can add platform or compliance plugins without changing the dashboard, so the plugin library grows with the community and adapts to any platform or country. The code is open, so we compete on the plugin ecosystem, Indian regulatory know-how and managed hosting.

**How will an open-source product earn?**
Open core: a free Community Edition (AGPL-3.0) and a paid Enterprise Edition (multi-entity firm workspace, advanced SSO and RBAC, managed hosting, SLA support). Services are limited to pilot onboarding. The free and paid split is finalised after pilots.

**Can two founders deliver in six months?**
The scope is a prototype: 3 platform plugins, 1 compliance plugin and basic RBAC, SSO, export and auditor portal. Founders use AI-assisted development with human review, students help with tests and documentation, and the code is public from day one. Depth and launch hardening come after pilots.

**Why would non-technical teams use an open-source tool?**
They will not self-host. Pilots and paid plans run on VayuX-managed hosting in India. Self-hosting stays optional for teams with DevOps.

**What if rules or timelines change?**
Compliance plugins hold the control mappings, so rule changes are plugin updates, not core changes. Enterprise buyers ask for ISO 27001 and similar evidence regardless of regulatory dates.

---

## 15. Assumptions and items to confirm

- The budget split between instalments is to be confirmed with the SSIP cell.
- The trademark budget line shrinks if SSIP IP support covers it.
- Quotations are still to be provided for the DPDP plugin review and the security review.
- The market funnel (25% and 5%) and the price of about ₹60,000 a year are assumptions to be tested in pilots and validated against commercial quotes.
- The technical approach is proposed and may change as the first plugins are built.
- The competitor comparison is our assessment from public information.

**Sources:** PIB (DPDP Rules 2025); CERT-In Directions 2022; Ministry of Commerce and Industry (startup count, 31 March 2026); Inc42 tracker (2026); MarketsandMarkets (India eGRC market).
