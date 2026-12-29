# Asset inventory

Status: domain logic landed (`core::assets`, issue #56) — register,
plugin suggestions and applicability hints. SQLite persistence, API
routes, the dashboard page and reading live plugin output are the
remaining wiring.

- Each asset records type, owner, location/hosting, data classification
  (public / internal / confidential / restricted), criticality, and
  links to controls, risks and evidence.
- Installed platform plugins can suggest assets; suggestions are
  deduplicated by name, marked `plugin_suggested`, and start with an
  unconfirmed owner so a human confirms owner and classification.
- Classification drives applicability hints (for example restricted
  data stores hint encryption, access review, backup-restore testing
  and retention). Hints are scoping starting points, not legal
  determinations.
