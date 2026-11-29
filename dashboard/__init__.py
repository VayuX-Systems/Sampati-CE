# SPDX-License-Identifier: AGPL-3.0
"""Sampati dashboard core.

Standard library only on purpose: no framework, no ORM, no template engine.
The dashboard owns the ledger, the verification engine and the UI.  Plugins are
separate processes and are split into two kinds with different jobs:

  platform   - fetches data from a SaaS/cloud platform, emits evidence
  compliance - declares a framework's controls and the rules that verify them
"""

__version__ = "0.1.0-dev"
