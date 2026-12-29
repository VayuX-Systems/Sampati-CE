# Notifications and ticketing integrations

Status: event model, preferences and payload builders landed
(`core::notifications`, issue #57). Delivery wiring is the remaining
step: SMTP sending, Slack/Teams webhook POSTs (reusing the SSRF-safe
delivery in `core::webhooks`), Jira create/update sync and a settings
UI. Nothing sends anywhere yet.

- Events: new finding, overdue remediation, evidence expiring,
  collection failure.
- Preferences are per channel (email, Slack, Teams, Jira) with
  per-event muting, and default to **off** — no spam defaults.
- Every notification carries a stable dedup key derived from the event
  and entity reference. Jira payloads carry it as a label so sync can
  find the existing ticket instead of creating duplicates; status sync
  back from Jira is part of the remaining wiring.
- Payload builders are pure functions tested against the expected
  Slack, Teams (Adaptive Card), email and Jira Cloud shapes.
