# Risk register

Status: domain logic landed (`core::risks`, issue #55) — scoring,
residual risk, control/finding links and heatmap data. SQLite
persistence, API routes and the dashboard heatmap view are the
remaining wiring.

- Each risk records asset/process, threat, likelihood x impact (1-5
  each), owner, treatment plan, review date and status
  (open / treating / accepted / closed).
- Bands: score 1-4 low, 5-9 medium, 10-16 high, 17-25 critical.
  Residual likelihood/impact after treatment give the residual score,
  so treatment effect is evidence, not assertion.
- Risks link to control and finding IDs; `risks_for_control` feeds the
  posture view so a failing control shows the risks it carries.
- `heatmap()` returns the 5x5 open-risk counts the dashboard renders.
