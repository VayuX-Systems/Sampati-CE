# SPDX-License-Identifier: AGPL-3.0
"""Server-rendered HTML for the three dashboard screens.

No template engine.  Each function returns a complete HTML document with inline
CSS and Tailwind via CDN.

Design tokens:
- Paper `#F5F3EF`, Ink `#0F1113`, Ink-muted `#5A5E62`, Rule `#D6D3CC`
- Status: Pass `#166534`, Gap `#B91C1C`, Warn `#854D0E`
- Accent `#2563EB` (interactive only)
- Type: Space Grotesk (UI), IBM Plex Sans (body), JetBrains Mono (data)
- Radius 2px, 1px borders, tabular numerals
"""

from __future__ import annotations

import html as _html
import re
from datetime import datetime, timezone
from pathlib import Path

from .db import connect, jloads


# ---------------------------------------------------------------------------
# Shared shell
# ---------------------------------------------------------------------------

BASE_CSS = """
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Space+Grotesk:wght@400;500;600;700&family=IBM+Plex+Sans:wght@400;500;600&family=JetBrains+Mono:wght@400;500;600&display=swap" rel="stylesheet">
<script src="https://cdn.tailwindcss.com"></script>
<style>
  :root {
    --paper:#F5F3EF; --ink:#0F1113; --ink-muted:#5A5E62; --rule:#D6D3CC;
    --pass:#166534; --gap:#B91C1C; --warn:#854D0E; --accent:#2563EB;
  }
  * { box-sizing:border-box; }
  html { font-size: 16px; }
  body {
    font-family:"IBM Plex Sans",system-ui,sans-serif;
    background:var(--paper); color:var(--ink);
    line-height: 1.5;
    -webkit-font-smoothing: antialiased;
  }
  h1,h2,h3,h4,h5,h6,
  .font-display { font-family:"Space Grotesk",system-ui,sans-serif; }
  .mono { font-family:"JetBrains Mono",ui-monospace,monospace; font-variant-numeric:tabular-nums; }

  a { color:var(--accent); text-decoration:none; }
  a:hover { text-decoration:underline; }

  /* Layout */
  .sidebar {
    width: 260px; flex-shrink: 0;
    background:white; border-right:1px solid var(--rule);
  }
  .sidebar-header {
    padding: 20px 24px; border-bottom:1px solid var(--rule);
  }
  .sidebar-title {
    font-family:"Space Grotesk",system-ui,sans-serif;
    font-size: 1.125rem; font-weight: 700; letter-spacing: -0.02em;
  }
  .sidebar-version { font-size: 0.75rem; color:var(--ink-muted); margin-top: 4px; }
  .sidebar-nav { padding: 16px 12px; display:flex; flex-direction:column; gap:4px; }
  .sidebar-nav a {
    display:block; padding: 10px 14px; border-radius:2px;
    color:var(--ink); font-weight:500; font-size:0.875rem;
    transition: background 120ms, color 120ms;
  }
  .sidebar-nav a:hover { background:#F0EDE8; color:var(--ink); text-decoration:none; }
  .sidebar-nav a.active {
    background:#E8F5EE; color:var(--pass); font-weight:600;
  }
  .sidebar-footer {
    position:absolute; bottom:0; left:0; right:0;
    padding: 16px 24px; border-top:1px solid var(--rule);
    font-size: 0.75rem; color:var(--ink-muted);
  }
  .sidebar-footer a { margin-right: 16px; }
  .sidebar-footer a:last-child { margin-right: 0; }

  /* Main */
  .main { flex: 1; min-width: 0; padding: 32px 40px; }
  @media (max-width: 1024px) { .main { padding: 24px; } }
  @media (max-width: 768px) { .main { padding: 16px; } }

  .page-header {
    display:flex; align-items:center; justify-content:space-between;
    margin-bottom: 32px; gap: 16px; flex-wrap: wrap;
  }
  .page-title {
    font-family:"Space Grotesk",system-ui,sans-serif;
    font-size: 1.5rem; font-weight: 700; letter-spacing: -0.02em;
  }
  @media (max-width: 640px) { .page-title { font-size: 1.25rem; } }

  /* Panels (not cards) */
  .panel {
    background:white; border:1px solid var(--rule); border-radius:2px;
  }
  .panel-header {
    padding: 16px 20px; border-bottom:1px solid var(--rule);
    display:flex; align-items:center; justify-content:space-between;
    gap: 12px; flex-wrap: wrap;
  }
  .panel-title {
    font-family:"Space Grotesk",system-ui,sans-serif;
    font-size: 0.875rem; font-weight: 600;
  }
  .panel-body { padding: 20px; }
  .panel-body.compact { padding: 16px 20px; }

  /* Buttons */
  .btn {
    display:inline-flex; align-items:center; gap:8px;
    padding: 8px 14px; border:1px solid var(--rule); border-radius:2px;
    background:white; cursor:pointer; font:inherit;
    font-family:"Space Grotesk",system-ui,sans-serif;
    font-size: 0.8125rem; font-weight: 500;
    transition: background 120ms, border-color 120ms, color 120ms;
  }
  .btn:hover { background:#F0EDE8; text-decoration:none; }
  .btn:active { background:#E8E5DF; }
  .btn:focus-visible { outline:none; border-color:var(--accent); box-shadow:0 0 0 2px #DBEAFE; }

  .btn-primary {
    background:var(--pass); border-color:var(--pass); color:white;
  }
  .btn-primary:hover { background:#14532D; border-color:#14532D; }
  .btn-primary:focus-visible { box-shadow:0 0 0 2px #D1FAE5; }

  .btn-secondary {
    background:var(--accent); border-color:var(--accent); color:white;
  }
  .btn-secondary:hover { background:#1D4ED8; border-color:#1D4ED8; }
  .btn-secondary:focus-visible { box-shadow:0 0 0 2px #DBEAFE; }

  .btn-danger {
    border-color:var(--gap); color:var(--gap); background:white;
  }
  .btn-danger:hover { background:#FEF2F2; }
  .btn-danger:focus-visible { box-shadow:0 0 0 2px #FECACA; }

  .btn-sm { padding: 6px 10px; font-size: 0.75rem; }
  .btn-ghost { background:transparent; border-color:transparent; color:var(--ink-muted); }
  .btn-ghost:hover { background:#F0EDE8; color:var(--ink); }

  /* Status badges */
  .status-badge {
    display:inline-flex; align-items:center; gap:6px;
    padding: 4px 10px; border-radius:2px;
    font-size: 0.75rem; font-weight: 600;
    font-family:"Space Grotesk",system-ui,sans-serif;
    letter-spacing: 0.02em; text-transform: uppercase;
  }
  .status-pass { background:#ECFDF3; color:var(--pass); border:1px solid #BBF7D0; }
  .status-gap { background:#FEF2F2; color:var(--gap); border:1px solid #FECACA; }
  .status-warn { background:#FFFBEB; color:var(--warn); border:1px solid #FDE68A; }

  /* Badge */
  .badge {
    display:inline-block; padding: 2px 8px; border-radius:2px;
    font-size: 0.6875rem; font-weight: 600;
    font-family:"Space Grotesk",system-ui,sans-serif;
    letter-spacing: 0.02em; text-transform: uppercase;
    background:#F0EDE8; color:var(--ink);
  }
  .badge-secret { background:#FEF2F2; color:var(--gap); }
  .badge-muted { background:#F0EDE8; color:var(--ink-muted); }

  /* Ribbon */
  .ribbon {
    display:flex; gap:2px; flex-wrap:wrap;
    max-width: 100%;
  }
  .ribbon-cell {
    width: 12px; height: 12px; border-radius: 1.5px;
    flex-shrink: 0;
  }
  .ribbon-pass { background:var(--pass); }
  .ribbon-gap { background:var(--gap); }
  .ribbon-warn { background:var(--warn); }

  /* Progress ring */
  .progress-ring { width: 120px; height: 120px; transform: rotate(-90deg); }
  .progress-ring-bg { fill:none; stroke:var(--rule); stroke-width: 6; }
  .progress-ring-fg {
    fill:none; stroke-width: 6; stroke-linecap:round;
    transition: stroke-dashoffset 400ms ease-out;
  }
  .progress-ring-pass { stroke:var(--pass); }
  .progress-ring-gap { stroke:var(--gap); }
  .progress-ring-warn { stroke:var(--warn); }

  .ring-wrap {
    position: relative; display: inline-flex;
    width: 120px; height: 120px; margin: 0 auto;
  }
  .ring-center {
    position: absolute; inset: 0;
    display: flex; flex-direction: column;
    align-items: center; justify-content: center; gap: 2px;
    pointer-events: none;
  }
  .ring-pct {
    font-family:"Space Grotesk",system-ui,sans-serif;
    font-size: 2rem; font-weight: 700; letter-spacing: -0.03em;
    line-height: 1;
  }
  .ring-detail {
    font-size: 0.75rem; color: var(--ink-muted);
    letter-spacing: 0.02em; white-space: nowrap;
  }

  /* Tables */
  table { width: 100%; border-collapse: collapse; font-size: 0.8125rem; }
  th, td { padding: 10px 12px; border-bottom: 1px solid var(--rule); text-align: left; }
  th {
    background:#FAF9F7; font-weight: 600; font-size: 0.6875rem;
    text-transform: uppercase; letter-spacing: 0.04em; color: var(--ink-muted);
    font-family:"Space Grotesk",system-ui,sans-serif;
  }
  td { font-size: 0.8125rem; }
  tr:last-child td { border-bottom: none; }
  tr:hover td { background:#FAF9F7; }
  td.mono { font-family:"JetBrains Mono",ui-monospace,monospace; font-size: 0.75rem; }
  td.truncate { max-width: 280px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  /* Expandable rationale */
  .rationale-cell { cursor: pointer; max-width: 320px; position: relative; }
  .rationale-text {
    display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  }
  .rationale-cell.expanded { max-width: 520px; }
  .rationale-cell.expanded .rationale-text { white-space: normal; text-overflow: clip; }
  .rationale-toggle {
    display: inline-block; margin-left: 8px;
    font-family:"Space Grotesk",system-ui,sans-serif;
    font-size: 0.6875rem; font-weight: 600; letter-spacing: 0.02em; text-transform: uppercase;
    color: var(--accent);
  }
  .rationale-cell:hover { background: #FAF9F7; }

  /* Forms */
  input, select, textarea {
    border:1px solid var(--rule); border-radius:2px;
    padding: 8px 12px; font:inherit;
    font-family:"IBM Plex Sans",system-ui,sans-serif;
    background:white; color:var(--ink);
    transition: border-color 120ms, box-shadow 120ms;
  }
  input:focus, select:focus, textarea:focus {
    outline:none; border-color:var(--accent); box-shadow:0 0 0 2px #DBEAFE;
  }
  input::placeholder { color:var(--ink-muted); }
  label { display:block; font-size: 0.75rem; font-weight: 500; margin-bottom: 6px; color:var(--ink-muted); }
  .form-row { display:flex; flex-direction:column; gap: 16px; }
  @media (min-width: 640px) { .form-row { flex-direction:row; } }
  .form-row > * { flex: 1; }

  /* Details/summary */
  details { border:1px solid var(--rule); border-radius:2px; background:white; overflow:hidden; }
  details > summary {
    padding: 12px 16px; cursor:pointer; font-weight:500; font-size: 0.8125rem;
    background:#FAF9F7; border-bottom:1px solid var(--rule);
    list-style: none; user-select: none;
  }
  details > summary::-webkit-details-marker { display: none; }
  details > summary::after {
    content: ""; display:inline-block; width: 10px; height: 10px;
    margin-left: 8px; background: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%235A5E62' stroke-width='2'%3E%3Cpolyline points='6 9 12 15 18 9'%3E%3C/polyline%3E%3C/svg%3E") center/contain no-repeat;
    transition: transform 150ms;
  }
  details[open] > summary::after { transform: rotate(180deg); }
  details > .details-content { padding: 16px; }

  /* Setup guide (each plugin's own SETUP.md, rendered inline) */
  .setup-doc { padding: 16px; }
  .setup-doc .setup-h1, .setup-doc .setup-h2, .setup-doc .setup-h3 {
    font-family:"Space Grotesk",system-ui,sans-serif;
    margin: 18px 0 8px; line-height: 1.3;
  }
  .setup-doc .setup-h1 { font-size: 1.125rem; font-weight: 700; letter-spacing: -0.02em; }
  .setup-doc .setup-h2 { font-size: 1rem; font-weight: 600; }
  .setup-doc .setup-h3 { font-size: 0.9375rem; font-weight: 600; }
  .setup-doc p { font-size: 0.8125rem; line-height: 1.6; margin: 8px 0; color: var(--ink); }
  .setup-doc ul { margin: 8px 0; padding-left: 20px; }
  .setup-doc li { font-size: 0.8125rem; line-height: 1.6; margin: 2px 0; }
  .setup-doc code {
    font-family:"JetBrains Mono",ui-monospace,monospace; font-size: 0.75rem;
    background: #F0EDE8; padding: 1px 5px; border-radius: 2px;
  }
  .setup-doc .setup-code {
    background: #0F1113; color: #E6E4DE; padding: 12px 14px; border-radius: 2px;
    font-family:"JetBrains Mono",ui-monospace,monospace; font-size: 0.75rem;
    overflow-x: auto; margin: 10px 0; white-space: pre;
  }
  .table-wrap { overflow-x: auto; margin: 10px 0; }
  .setup-table { width: 100%; font-size: 0.75rem; }
  .setup-table th, .setup-table td { padding: 6px 10px; text-align: left; border-bottom: 1px solid var(--rule); }
  .setup-table th { background: #FAF9F7; font-weight: 600; font-size: 0.6875rem; text-transform: uppercase; letter-spacing: 0.03em; color: var(--ink-muted); }
  .setup-table td code { font-size: 0.7rem; }

  /* Empty state */
  .empty-state {
    padding: 48px 24px; text-align: center; color: var(--ink-muted);
  }
  .empty-state-icon {
    width: 64px; height: 64px; margin: 0 auto 16px; opacity: 0.4;
  }
  .empty-state-title {
    font-family:"Space Grotesk",system-ui,sans-serif;
    font-size: 1.125rem; font-weight: 600; color: var(--ink); margin-bottom: 8px;
  }
  .empty-state-text { font-size: 0.875rem; line-height: 1.6; }

  /* Grid */
  .grid-2 { display:grid; gap: 24px; grid-template-columns: 1fr; }
  @media (min-width: 1024px) { .grid-2 { grid-template-columns: 1fr 360px; } }
  .grid-2-equal { display:grid; gap: 24px; grid-template-columns: 1fr; }
  @media (min-width: 1024px) { .grid-2-equal { grid-template-columns: 1fr 1fr; } }

  /* Mobile sidebar */
  @media (max-width: 1023px) {
    .sidebar { position:fixed; left:-280px; top:0; bottom:0; z-index:50; transition:left 200ms ease; width:260px; height:100vh; overflow-y:auto; }
    .sidebar.open { left:0; }
    .sidebar-overlay { display:none; position:fixed; inset:0; background:rgba(15,17,19,.4); z-index:40; }
    .sidebar-overlay.open { display:block; }
    .mobile-menu-btn { display:flex; align-items:center; justify-content:center; width:40px; height:40px; border-radius:2px; border:1px solid var(--rule); background:white; }
    .mobile-menu-btn:hover { background:#F0EDE8; }
  }
  @media (min-width: 1024px) { .mobile-menu-btn, .sidebar-overlay { display:none; } }

  /* Scrollbar */
  ::-webkit-scrollbar { width: 8px; height: 8px; }
  ::-webkit-scrollbar-track { background: transparent; }
  ::-webkit-scrollbar-thumb { background: var(--rule); border-radius: 4px; }
  ::-webkit-scrollbar-thumb:hover { background: #C8C5BC; }

  /* Reduced motion */
  @media (prefers-reduced-motion: reduce) {
    *, *::before, *::after {
      animation-duration: 0.01ms !important;
      animation-iteration-count: 1 !important;
      transition-duration: 0.01ms !important;
    }
  }
</style>
"""


def _shell(title: str, body: str, current: str = "") -> str:
    nav_items = [
        ("/overview", "Overview", "Overview"),
        ("/findings", "Findings", "Findings"),
        ("/plugins", "Plugins", "Plugins"),
    ]
    sidebar = "".join(
        f'<a href="{href}" class="{"active" if current == key else ""}">{label}</a>'
        for href, label, key in nav_items
    )
    return f"""<!doctype html>
<html lang="en-IN">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{title} — Sampati</title>
  {BASE_CSS}
</head>
<body class="min-h-screen flex">
  <aside class="sidebar flex flex-col relative" id="sidebar" role="navigation" aria-label="Main navigation">
    <div class="sidebar-header">
      <h1 class="sidebar-title mono">Sampati</h1>
      <p class="sidebar-version">v0.1 prototype</p>
    </div>
    <nav class="sidebar-nav flex-1 overflow-y-auto" aria-label="Pages">{sidebar}</nav>
    <div class="sidebar-footer">
      <a href="https://github.com/vayux-systems/sampati" target="_blank" rel="noopener">Source</a>
      <a href="https://vayux.systems/sampati" target="_blank" rel="noopener">Docs</a>
    </div>
  </aside>
  <div class="sidebar-overlay" id="sidebarOverlay" onclick="toggleSidebar()" aria-hidden="true"></div>
  <main class="main" role="main">
    <header class="page-header" role="banner">
      <button class="mobile-menu-btn" onclick="toggleSidebar()" aria-label="Toggle menu" aria-expanded="false">
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <line x1="3" y1="6" x2="21" y2="6"></line><line x1="3" y1="12" x2="21" y2="12"></line><line x1="3" y1="18" x2="21" y2="18"></line>
        </svg>
      </button>
      <h2 class="page-title font-display">{title}</h2>
      <div class="w-10"></div>
    </header>
    {body}
  </main>
  <script>
    function toggleSidebar() {{
      const sidebar = document.getElementById('sidebar');
      const overlay = document.getElementById('sidebarOverlay');
      const btn = document.querySelector('.mobile-menu-btn');
      const isOpen = sidebar.classList.toggle('open');
      overlay.classList.toggle('open');
      if (btn) btn.setAttribute('aria-expanded', isOpen);
    }}

    function savePluginConfig(event, pluginId) {{
      event.preventDefault();
      const form = event.target;
      const data = {{}};
      const inputs = form.querySelectorAll('input[name^="cfg_"]');
      inputs.forEach(input => {{
        const key = input.name.replace('cfg_' + pluginId + '_', '');
        if (input.type === 'checkbox') {{
          data[key] = input.checked;
        }} else if (input.value !== '') {{
          data[key] = input.value;
        }}
      }});
      fetch('/api/plugins/' + pluginId + '/config', {{
        method: 'POST',
        headers: {{'Content-Type': 'application/json'}},
        body: JSON.stringify(data)
      }}).then(r => r.json()).then(res => {{
        if (res.ok) {{
          alert('Saved');
          location.reload();
        }} else {{
          alert('Error: ' + (res.message || res.error || 'unknown'));
        }}
      }});
    }}

    function togglePlugin(pluginId, enabled) {{
      // Could add an API endpoint for this later
      location.reload();
    }}

    function deletePlugin(pluginId) {{
      if (confirm('Remove this plugin from the registry?')) {{
        // TODO: implement delete endpoint
        alert('Not implemented yet');
      }}
    }}

    // Expandable rationale cells
    document.querySelectorAll('.rationale-cell[data-expandable]').forEach(function(cell) {{
      cell.addEventListener('click', function() {{
        cell.classList.toggle('expanded');
        var t = cell.querySelector('.rationale-toggle');
        if (t) t.textContent = cell.classList.contains('expanded') ? 'collapse' : 'expand';
      }});
    }});
  </script>
</body>
</html>"""


# ---------------------------------------------------------------------------
# Overview
# ---------------------------------------------------------------------------


def overview_page(conn) -> str:
    # Latest run
    run = conn.execute("SELECT * FROM runs ORDER BY started_at DESC LIMIT 1").fetchone()
    if not run:
        return _shell("Overview", _empty_state(
            "No evaluation yet",
            "Configure your platform plugins with real credentials, then run an evaluation.",
            primary_action='<a href="/plugins" class="btn btn-primary">Go to Plugins</a>'
        ), "Overview")

    # Control results for this run
    results = conn.execute(
        """SELECT cr.*, c.name, c.objective, c.framework, c.refs, c.requires
           FROM control_results cr JOIN controls c ON c.id = cr.control_id
           WHERE cr.run_id = ? ORDER BY c.position, c.id""",
        (run["id"],)
    ).fetchall()

    pass_count = run["pass_count"]
    gap_count = run["gap_count"]
    unknown_count = run["unknown_count"]
    total = run["total"]
    pct = round((pass_count / total * 100) if total else 0)

    # Ribbon cells
    ribbon = ""
    for row in results:
        if row["status"] == "pass":
            ribbon += '<div class="ribbon-cell ribbon-pass" title="pass" aria-label="pass"></div>'
        elif row["status"] == "gap":
            ribbon += '<div class="ribbon-cell ribbon-gap" title="gap" aria-label="gap"></div>'
        else:
            ribbon += '<div class="ribbon-cell ribbon-warn" title="unknown" aria-label="unknown"></div>'

    # Ring SVG - segmented arcs
    radius = 48
    cx = cy = 54
    circumference = 2 * 3.14159 * radius
    offset_pass = circumference * (1 - pass_count / max(total, 1))
    offset_gap = circumference * (1 - (pass_count + gap_count) / max(total, 1))

    ring_svg = f"""
    <div class="ring-wrap">
      <svg class="progress-ring" viewBox="0 0 108 108" aria-hidden="true">
        <circle class="progress-ring-bg" cx="{cx}" cy="{cy}" r="{radius}"></circle>
        <circle class="progress-ring-fg progress-ring-warn"
                cx="{cx}" cy="{cy}" r="{radius}"
                stroke-dasharray="{circumference}" stroke-dashoffset="{circumference}"></circle>
        <circle class="progress-ring-fg progress-ring-gap"
                cx="{cx}" cy="{cy}" r="{radius}"
                stroke-dasharray="{circumference}" stroke-dashoffset="{offset_gap}"></circle>
        <circle class="progress-ring-fg progress-ring-pass"
                cx="{cx}" cy="{cy}" r="{radius}"
                stroke-dasharray="{circumference}" stroke-dashoffset="{offset_pass}"></circle>
      </svg>
      <div class="ring-center">
        <div class="ring-pct">{pct}%</div>
        <div class="ring-detail">{pass_count} P · {gap_count} G · {unknown_count} U</div>
      </div>
    </div>"""

    # Control table
    table_rows = ""
    if results:
        for row in results:
            status = row["status"]
            badge_class = {"pass": "status-pass", "gap": "status-gap", "unknown": "status-warn"}[status]
            requires = jloads(row["requires"], [])
            sources_badges = "".join(f'<span class="badge mono">{r}</span>' for r in requires)
            rationale = (row["rationale"] or "—").strip() or "—"
            expandable = len(rationale) > 60
            table_rows += f"""
            <tr>
              <td class="mono">{row['control_id']}</td>
              <td>{row['name']}</td>
              <td>{sources_badges or '<span class="badge badge-muted">—</span>'}</td>
              <td><span class="status-badge {badge_class}">{status}</span></td>
              <td class="rationale-cell text-sm text-ink-muted"{' data-expandable="true"' if expandable else ''}><span class="rationale-text">{rationale}</span>{' <span class="rationale-toggle">expand</span>' if expandable else ''}</td>
            </tr>"""

    body = f"""
    <div class="grid-2">
      <section class="panel">
        <div class="panel-header">
          <h3 class="panel-title font-display">Controls</h3>
          <span class="badge mono">{pass_count} / {total} passing</span>
        </div>
        <div class="panel-body">
          <div class="ribbon mb-6" role="img" aria-label="Control statuses: {pass_count} pass, {gap_count} gap, {unknown_count} unknown">{ribbon}</div>
          <div style="overflow-x:auto;">
            <table>
              <thead>
                <tr>
                  <th style="width: 100px;">Control</th>
                  <th>Name</th>
                  <th style="width: 160px;">Sources</th>
                  <th style="width: 100px;">Status</th>
                  <th>Rationale</th>
                </tr>
              </thead>
              <tbody>{table_rows}</tbody>
            </table>
          </div>
        </div>
      </section>

      <aside class="space-y-6">
        <div class="panel">
          <div class="panel-body text-center">
            <h3 class="panel-title font-display mb-5">Compliance score</h3>
            {ring_svg}
            <div class="flex justify-center gap-6 text-xs text-ink-muted mt-5">
              <span class="flex items-center gap-1.5"><span class="inline-block w-3 h-3 rounded-sm" style="background:var(--pass)"></span>Pass</span>
              <span class="flex items-center gap-1.5"><span class="inline-block w-3 h-3 rounded-sm" style="background:var(--gap)"></span>Gap</span>
              <span class="flex items-center gap-1.5"><span class="inline-block w-3 h-3 rounded-sm" style="background:var(--warn)"></span>Unknown</span>
            </div>
          </div>
        </div>

        <div class="panel">
          <div class="panel-header"><h3 class="panel-title font-display">Last evaluation</h3></div>
          <div class="panel-body compact">
            <dl class="space-y-3 text-sm">
              <div class="flex justify-between"><dt class="text-ink-muted">Run ID</dt><dd class="mono text-right max-w-xs truncate">{run['id']}</dd></div>
              <div class="flex justify-between"><dt class="text-ink-muted">Started</dt><dd>{_fmt(run['started_at'])}</dd></div>
              <div class="flex justify-between"><dt class="text-ink-muted">Finished</dt><dd>{_fmt(run['finished_at']) or '—'}</dd></div>
              <div class="flex justify-between"><dt class="text-ink-muted">Trigger</dt><dd>{run['trigger']}</dd></div>
            </dl>
          </div>
        </div>

        <div class="panel">
          <div class="panel-header"><h3 class="panel-title font-display">Quick actions</h3></div>
          <div class="panel-body compact">
            <div class="flex flex-col gap-3">
              <form method="post" action="/api/evaluate"><button class="btn btn-primary w-full" type="submit">Run evaluation</button></form>
            </div>
          </div>
        </div>
      </aside>
    </div>"""
    return _shell("Overview", body, "Overview")


def _empty_state(title: str, body: str, primary_action: str = "") -> str:
    action_html = f'<div class="mt-6">{primary_action}</div>' if primary_action else ''
    return f"""<div class="panel">
      <div class="panel-body empty-state">
        <svg class="empty-state-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
          <circle cx="12" cy="12" r="10"></circle><line x1="12" y1="8" x2="12" y2="12"></line><line x1="12" y1="16" x2="12.01" y2="16"></line>
        </svg>
        <h3 class="empty-state-title">{title}</h3>
        <p class="empty-state-text">{body}</p>
        {action_html}
      </div>
    </div>"""


# ---------------------------------------------------------------------------
# Findings
# ---------------------------------------------------------------------------


def findings_page(conn) -> str:
    # Open findings with their latest evidence
    findings = conn.execute(
        """SELECT f.*, cr.status, cr.rationale, c.name as control_name, c.objective
           FROM findings f
           JOIN control_results cr ON cr.control_id = f.control_id
           JOIN controls c ON c.id = f.control_id
           WHERE f.status = 'open'
           ORDER BY f.opened_at DESC"""
    ).fetchall()

    if not findings:
        return _shell("Findings", _empty_state(
            "No open findings",
            "When an evaluation runs and a control has a gap, a finding is opened here. Resolved findings disappear from this view but stay in the ledger.",
            primary_action='<a href="/overview" class="btn btn-primary">Back to Overview</a>'
        ), "Findings")

    rows = ""
    for f in findings:
        # Evidence for this control in the latest run
        ev = conn.execute(
            """SELECT * FROM control_evidence WHERE control_id = ?
               ORDER BY collected_at DESC LIMIT 5""",
            (f["control_id"],)
        ).fetchall()

        detail_rows = ""
        for e in ev:
            detail = jloads(e["detail"], {})
            detail_str = ", ".join(f"{k}: {v}" for k, v in list(detail.items())[:4])
            detail_rows += f"""<tr>
              <td class="mono">{e['source_type']}</td>
              <td>{e['label']}</td>
              <td class="mono text-sm">{e['external_id']}</td>
              <td class="text-sm text-ink-muted">{_fmt(e['collected_at'])}</td>
              <td class="text-sm">{detail_str}</td>
            </tr>"""

        status_badge = "status-gap" if f["status"] == "gap" else "status-pass"
        rows += f"""
        <div class="panel mb-4">
          <div class="panel-header">
            <div class="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-2">
              <div>
                <div class="font-display mono text-sm">{f['control_id']}</div>
                <div class="text-sm text-ink-muted">{f['control_name']}</div>
              </div>
              <div class="flex items-center gap-2 flex-wrap">
                <span class="status-badge {status_badge}">{f['status']}</span>
                <span class="badge">{f['severity']}</span>
              </div>
            </div>
          </div>
          <div class="panel-body" style="padding-top: 12px; padding-bottom: 0;">
            <p class="text-sm text-ink-muted mb-4">{f['rationale']}</p>
            <div style="overflow-x:auto;">
              <table class="text-xs">
                <thead><tr>
                  <th style="width: 120px;">Source</th><th>Label</th><th style="width: 140px;">Resource</th>
                  <th style="width: 140px;">Collected</th><th>Detail</th>
                </tr></thead>
                <tbody>{detail_rows or '<tr><td colspan="5" class="text-ink-muted py-6 text-center">No evidence linked</td></tr>'}</tbody>
              </table>
            </div>
          </div>
        </div>"""

    body = f"""<div class="panel">
      <div class="panel-header">
        <h3 class="panel-title font-display">Open findings ({len(findings)})</h3>
        <a href="/overview" class="btn btn-sm btn-secondary">Back to Overview</a>
      </div>
      <div class="panel-body" style="padding-top: 0;">{rows}</div>
    </div>"""
    return _shell("Findings", body, "Findings")


# ---------------------------------------------------------------------------
# Plugins
# ---------------------------------------------------------------------------


def plugins_page(conn) -> str:
    platform = [dict(r) for r in conn.execute(
        "SELECT * FROM plugins WHERE kind='platform' ORDER BY key"
    ).fetchall()]
    compliance = [dict(r) for r in conn.execute(
        "SELECT * FROM plugins WHERE kind='compliance' ORDER BY key"
    ).fetchall()]

    def render_plugin(p):
        enabled = bool(p["enabled"])
        status_text = p.get("last_status", "never run")
        first_word = (status_text or "").lower().split()
        status_class = {
            "ok": "status-pass", "success": "status-pass",
            "error": "status-gap", "auth": "status-gap",
            "config": "status-gap", "runtime": "status-gap",
        }.get(first_word[0] if first_word else "", "status-warn")
        inputs = jloads(p["inputs"], [])
        stored = jloads(p.get("config", "{}"), {})

        input_rows = "".join(
            f'<tr>'
            f'<td class="mono">{i.get("name","")}</td>'
            f'<td>{i.get("label","")}</td>'
            f'<td><span class="badge {"badge-secret" if i.get("secret") else ""}">{"secret" if i.get("secret") else "plain"}</span></td>'
            f'<td><input type="{"password" if i.get("secret") else "text"}" '
            f'name="cfg_{p["id"]}_{i.get("name","")}" '
            f'value="{stored.get(i.get("name",""), "")}" '
            f'placeholder="{i.get("default","")}" '
            f'class="w-full" /></td>'
            f'</tr>'
            for i in inputs
        )
        sources = jloads(p["sources"], [])
        controls = jloads(p["controls"], [])
        extra = ""
        if sources:
            extra += '<div class="mt-3"><strong class="text-xs text-ink-muted">Sources:</strong> '
            extra += " ".join(f'<span class="badge mono">{s}</span>' for s in sources) + '</div>'
        if controls:
            extra += '<div class="mt-2"><strong class="text-xs text-ink-muted">Controls:</strong> '
            extra += " ".join(f'<span class="badge mono">{c}</span>' for c in controls) + '</div>'
        if p["framework"]:
            extra += f'<div class="mt-2"><strong class="text-xs text-ink-muted">Framework:</strong> {p["framework"]}</div>'

        return f"""
        <div class="panel mb-4">
          <div class="panel-header">
            <div class="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3">
              <div class="flex-1 min-w-0">
                <div class="flex items-center gap-2 flex-wrap">
                  <span class="mono font-display">{p['key']}</span>
                  <span class="badge">{p['kind']}</span>
                </div>
                <div class="text-sm text-ink-muted mt-1 truncate">{p['summary']}</div>
              </div>
              <div class="flex items-center gap-3 flex-wrap">
                <span class="status-badge {status_class}">{status_text}</span>
                <label class="flex items-center gap-2 text-sm cursor-pointer">
                  <input type="checkbox" {"checked" if enabled else ""}
                    onchange="togglePlugin('{p['id']}', this.checked)" />
                  <span>Enabled</span>
                </label>
              </div>
            </div>
          </div>
          {extra}
          <details class="mt-0">
            <summary>Configuration ({len(inputs)} inputs)</summary>
            <div class="details-content">
              <form class="mt-3" onsubmit="savePluginConfig(event, '{p["id"]}')">
                <div style="overflow-x:auto;">
                  <table class="w-full text-xs">
                    <thead><tr><th style="width: 120px;">Name</th><th>Label</th><th style="width: 80px;">Type</th><th>Value</th></tr></thead>
                    <tbody>{input_rows or '<tr><td colspan="4" class="text-ink-muted text-center py-4">No inputs declared</td></tr>'}</tbody>
                  </table>
                </div>
                <div class="mt-3 flex gap-2">
                  <button type="submit" class="btn btn-primary btn-sm">Save</button>
                </div>
              </form>
            </div>
          </details>
          {_setup_block(p)}
          {_plugin_actions(p) if p['kind'] == 'platform' else ''}
        </div>"""

    platform_html = "".join(render_plugin(p) for p in platform) or '<div class="panel"><div class="panel-body empty-state"><p class="empty-state-text">No platform plugins registered</p></div></div>'
    compliance_html = "".join(render_plugin(p) for p in compliance) or '<div class="panel"><div class="panel-body empty-state"><p class="empty-state-text">No compliance plugins registered</p></div></div>'

    body = f"""
    <div class="panel mb-4">
      <div class="panel-body compact">
        <div class="flex items-start gap-3">
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" class="text-ink-muted shrink-0 mt-0.5" aria-hidden="true"><circle cx="12" cy="12" r="10"></circle><line x1="12" y1="11" x2="12" y2="16"></line><line x1="12" y1="8" x2="12.01" y2="8"></line></svg>
          <div>
            <p class="text-sm font-medium">Getting started with a platform</p>
            <p class="text-sm text-ink-muted mt-1">Fill each platform's <strong>Configuration</strong> fields with read-only credentials, then click <strong>Collect live</strong>. Each plugin ships its own <code class="mono">SETUP.md</code> — expand the <strong>Setup guide</strong> on any card for the step-by-step (IAM user, GitHub token, Zoho OAuth, or the DPDP settings) for that platform.</p>
          </div>
        </div>
      </div>
    </div>
    <div class="grid-2-equal">
      <section class="panel">
        <div class="panel-header"><h3 class="panel-title font-display">Platform plugins</h3></div>
        <div class="panel-body" style="padding-top: 8px;">{platform_html}</div>
      </section>
      <section class="panel">
        <div class="panel-header"><h3 class="panel-title font-display">Compliance plugins</h3></div>
        <div class="panel-body" style="padding-top: 8px;">{compliance_html}</div>
      </section>
    </div>"""
    return _shell("Plugins", body, "Plugins")


def _setup_block(p) -> str:
    """A 'Setup guide' section rendered from the plugin's own SETUP.md, so the
    how-to-get-these-values instructions travel with the plugin (SDK convention)."""
    doc = _setup_doc(p.get("directory"))
    if not doc:
        return ""
    return f"""
    <details class="mt-3">
      <summary>Setup guide</summary>
      <div class="details-content setup-doc">{doc}</div>
    </details>"""


def _plugin_actions(p) -> str:
    return f"""
    <div class="mt-3 pt-3 border-t border-rule flex flex-wrap gap-2">
      <form method="post" action="/api/plugins/{p['id']}/collect" class="flex gap-2">
        <input type="hidden" name="mode" value="live" />
        <button class="btn btn-primary" type="submit">Collect live</button>
      </form>
      <button class="btn btn-danger btn-sm" onclick="deletePlugin('{p['id']}')">Remove</button>
    </div>"""


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _md_inline(text: str) -> str:
    """Escape HTML, then apply inline markdown: **bold**, *em*, `code`, links."""
    t = _html.escape(text)
    t = re.sub(r"`([^`]+)`", r'<code class="mono">\1</code>', t)
    t = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", t)
    t = re.sub(r"(?<!\*)\*([^*]+)\*(?!\*)", r"<em>\1</em>", t)
    t = re.sub(r"\[([^\]]+)\]\(([^)]+)\)", r'<a href="\2" target="_blank" rel="noopener">\1</a>', t)
    return t


def _markdown_block(md: str) -> str:
    """A tiny, dependency-free renderer for a plugin's SETUP.md.

    Good enough for headings, paragraphs, tables, lists and fenced code — the
    formats the setup guides use. Content is escaped, so a plugin cannot inject
    arbitrary HTML.
    """
    lines = md.replace("\r\n", "\n").split("\n")
    out: list[str] = []
    i = 0
    while i < len(lines):
        line = lines[i]
        # Fenced code
        if line.strip().startswith("```"):
            code: list[str] = []
            i += 1
            while i < len(lines) and not lines[i].strip().startswith("```"):
                code.append(lines[i])
                i += 1
            i += 1
            out.append('<pre class="setup-code"><code>' + _html.escape("\n".join(code)) + "</code></pre>")
            continue
        # Table: a line of cells followed by a |---| separator
        if "|" in line and i + 1 < len(lines) and set(lines[i + 1].strip()) <= set("|- :") and "-" in lines[i + 1]:
            header = [c.strip() for c in line.strip().strip("|").split("|")]
            i += 2
            rows = []
            while i < len(lines) and lines[i].strip().startswith("|"):
                rows.append([c.strip() for c in lines[i].strip().strip("|").split("|")])
                i += 1
            thead = "".join(f"<th>{_md_inline(c)}</th>" for c in header)
            tbody = "".join(
                "<tr>" + "".join(f"<td>{_md_inline(c)}</td>" for c in row) + "</tr>"
                for row in rows
            )
            out.append(f'<div class="table-wrap"><table class="setup-table"><thead><tr>{thead}</tr></thead><tbody>{tbody}</tbody></table></div>')
            continue
        # Heading
        m = re.match(r"^(#{1,4})\s+(.*)$", line)
        if m:
            level = min(len(m.group(1)), 6)
            out.append(f"<h{level} class=\"setup-h{len(m.group(1))}\">{_md_inline(m.group(2))}</h{level}>")
            i += 1
            continue
        # List item
        lm = re.match(r"^\s*[-*]\s+(.*)$", line)
        if lm:
            items = []
            while i < len(lines):
                mi = re.match(r"^\s*[-*]\s+(.*)$", lines[i])
                if not mi:
                    break
                items.append(f"<li>{_md_inline(mi.group(1))}</li>")
                i += 1
            out.append(f"<ul>{''.join(items)}</ul>")
            continue
        # Blank line / paragraph
        if line.strip() == "":
            i += 1
            continue
        # Collect a paragraph (consecutive non-blank, non-special lines)
        para = [line]
        i += 1
        while i < len(lines) and lines[i].strip() and not lines[i].strip().startswith(("#", "|", "```")) and not re.match(r"^\s*[-*]\s+", lines[i]):
            para.append(lines[i])
            i += 1
        out.append(f"<p>{_md_inline(' '.join(para))}</p>")
    return "\n".join(out)


def _setup_doc(directory: str | None) -> str:
    """Read and render a plugin's own SETUP.md (an SDK convention)."""
    if not directory:
        return ""
    path = Path(directory) / "SETUP.md"
    if not path.is_file():
        return ""
    try:
        return _markdown_block(path.read_text(encoding="utf-8"))
    except OSError:
        return ""


def _fmt(ts: str | None) -> str | None:
    if not ts:
        return None
    try:
        dt = datetime.fromisoformat(ts.replace("Z", "+00:00"))
        return dt.astimezone().strftime("%Y-%m-%d %H:%M")
    except ValueError:
        return ts[:16]