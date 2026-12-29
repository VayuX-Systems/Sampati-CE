# Policy management and acknowledgement tracking

Status: domain logic landed (`core::policies`, issue #54) — templates,
versioning, acknowledgement tracking and CSV evidence export. SQLite
persistence, API routes and a dashboard page are the remaining wiring.

- Built-in templates cover a DPDP privacy notice, ISO 27001 access
  control, incident response and data retention. Every template is
  marked "TEMPLATE — not legal advice" in its body; review and adapt
  before publishing.
- Publishing a new version keeps old acknowledgements on record but
  they no longer count as current, so `pending_users` and the
  acknowledgement rate always reflect the current version.
- Acknowledgement evidence exports as CSV with the policy's framework
  references (for example `ISO 27001 A.5.15; DPDP s.8(5)`) on every row,
  so it can be attached to the mapped controls as evidence.
- Each policy has an owner and a review date; overdue reviews are
  detectable with `is_review_overdue`.
