# SPDX-License-Identifier: AGPL-3.0
"""SQLite schema and connection handling.

SQLite rather than Postgres for the prototype because it needs no server to run
and no credentials to leak, and because the access pattern is a single writer
doing short transactions.  The schema is written so the one-line swap to
Postgres later is a translation, not a redesign: no SQLite-only features, every
JSON column is text, every primary key is TEXT.

Evidence is append-only.  Nothing in this schema updates an evidence record; a
new collection inserts a new batch.  That is what lets the dashboard say "this
control passed as of 14:43" and show the rows behind the claim.
"""

from __future__ import annotations

import json
import sqlite3
import uuid
from datetime import datetime, timezone
from pathlib import Path

from .config import CONFIG

SCHEMA_VERSION = 1

SCHEMA = """
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Both plugin kinds live here, told apart by kind.  Directory of origin is
-- remembered so the Plugins page can say where a plugin came from.
CREATE TABLE IF NOT EXISTS plugins (
    id            TEXT PRIMARY KEY,
    kind          TEXT NOT NULL CHECK (kind IN ('platform', 'compliance')),
    key           TEXT NOT NULL,
    name          TEXT NOT NULL,
    summary       TEXT NOT NULL DEFAULT '',
    directory     TEXT NOT NULL,
    entrypoint    TEXT NOT NULL DEFAULT '',
    protocol      INTEGER NOT NULL DEFAULT 1,
    version       TEXT NOT NULL DEFAULT '',
    inputs        TEXT NOT NULL DEFAULT '[]',  -- [{name,label,secret,default}]
    sources       TEXT NOT NULL DEFAULT '[]',  -- platform: source types it emits
    controls      TEXT NOT NULL DEFAULT '[]',  -- compliance: control ids declared
    framework     TEXT NOT NULL DEFAULT '',
    homepage      TEXT NOT NULL DEFAULT '',
    enabled       INTEGER NOT NULL DEFAULT 1,
    installed_at  TEXT NOT NULL,
    last_run_at   TEXT,
    last_status   TEXT,
    last_error    TEXT,
    last_error_at TEXT,
    config        TEXT NOT NULL DEFAULT '{}',  -- stored credential values
    methods       TEXT NOT NULL DEFAULT '[]',
    UNIQUE (kind, key)
);

-- One collection run by one platform plugin.  Append only.
CREATE TABLE IF NOT EXISTS evidence_batches (
    id           TEXT PRIMARY KEY,
    plugin_id    TEXT NOT NULL REFERENCES plugins(id) ON DELETE CASCADE,
    collected_at TEXT NOT NULL,
    environment  TEXT NOT NULL DEFAULT 'production',
    mode         TEXT NOT NULL DEFAULT 'live',     -- live
    record_count INTEGER NOT NULL DEFAULT 0,
    source_types TEXT NOT NULL DEFAULT '[]',
    digest       TEXT NOT NULL DEFAULT '',
    note         TEXT NOT NULL DEFAULT '',
    duration_ms  INTEGER NOT NULL DEFAULT 0
);

-- The raw facts.  Stored as latest-state per resource: re-collecting the same
-- resource updates its row in place (upsert on source_type + external_id) rather
-- than appending, so the table stays bounded by the number of distinct
-- resources, not by collections-times-resources.  evidence_batches remains the
-- append-only history of "a collection happened".  Indexed by source_type because
-- rules and queries select on it.
CREATE TABLE IF NOT EXISTS evidence_records (
    id          TEXT PRIMARY KEY,
    batch_id    TEXT NOT NULL REFERENCES evidence_batches(id) ON DELETE CASCADE,
    source_type TEXT NOT NULL,
    external_id TEXT NOT NULL DEFAULT '',
    captured_at TEXT NOT NULL,
    data        TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_evidence_source ON evidence_records (source_type, captured_at DESC);
CREATE INDEX IF NOT EXISTS idx_evidence_batch ON evidence_records (batch_id);

-- Controls as declared by a compliance plugin.  Rewritten on every evaluate,
-- so this table is a cache of plugin output, never edited by hand.
CREATE TABLE IF NOT EXISTS controls (
    id                   TEXT PRIMARY KEY,          -- framework:control id
    plugin_id            TEXT NOT NULL REFERENCES plugins(id) ON DELETE CASCADE,
    control_id           TEXT NOT NULL,
    name                 TEXT NOT NULL,
    objective            TEXT NOT NULL DEFAULT '',
    framework            TEXT NOT NULL DEFAULT '',
    refs           TEXT NOT NULL DEFAULT '[]',
    requires             TEXT NOT NULL DEFAULT '[]',
    position             INTEGER NOT NULL DEFAULT 0
);

-- One evaluation of everything.  Keeps the scoreboard able to show a trend
-- without recomputing history.
CREATE TABLE IF NOT EXISTS runs (
    id             TEXT PRIMARY KEY,
    started_at     TEXT NOT NULL,
    finished_at    TEXT,
    trigger        TEXT NOT NULL DEFAULT 'manual',   -- manual | seed | collect
    plugins        TEXT NOT NULL DEFAULT '[]',
    pass_count     INTEGER NOT NULL DEFAULT 0,
    gap_count      INTEGER NOT NULL DEFAULT 0,
    unknown_count  INTEGER NOT NULL DEFAULT 0,
    total          INTEGER NOT NULL DEFAULT 0,
    note           TEXT NOT NULL DEFAULT ''
);

-- Result per control per run.  rationale is the sentence an auditor reads.
CREATE TABLE IF NOT EXISTS control_results (
    id          TEXT PRIMARY KEY,
    run_id      TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    control_id  TEXT NOT NULL,
    status      TEXT NOT NULL CHECK (status IN ('pass', 'gap', 'unknown')),
    rationale   TEXT NOT NULL DEFAULT '',
    checked_at  TEXT NOT NULL,
    UNIQUE (run_id, control_id)
);

-- Which evidence answered which control, for the drill-down.  data is the
-- projected fields only, so the auditor sees exactly what was looked at.
CREATE TABLE IF NOT EXISTS control_evidence (
    id             TEXT PRIMARY KEY,
    run_id         TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    control_id     TEXT NOT NULL,
    source_type    TEXT NOT NULL,
    label          TEXT NOT NULL DEFAULT '',
    batch_id       TEXT,
    record_id      TEXT,
    external_id    TEXT NOT NULL DEFAULT '',
    collected_at   TEXT,
    detail         TEXT NOT NULL DEFAULT '{}'
);

-- A gap somebody owns.  Findings are derived from results, so resolving one is
-- a state change on the finding, never a rewrite of evidence.
CREATE TABLE IF NOT EXISTS findings (
    id                TEXT PRIMARY KEY,
    control_id        TEXT NOT NULL,
    first_seen_run    TEXT NOT NULL,
    last_seen_run     TEXT NOT NULL,
    status            TEXT NOT NULL DEFAULT 'open'
                      CHECK (status IN ('open', 'resolved', 'accepted')),
    severity          TEXT NOT NULL DEFAULT 'medium',
    owner             TEXT NOT NULL DEFAULT '',
    note              TEXT NOT NULL DEFAULT '',
    opened_at         TEXT NOT NULL,
    resolved_at       TEXT,
    last_observed     TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS events (
    id         TEXT PRIMARY KEY,
    at         TEXT NOT NULL,
    kind       TEXT NOT NULL,
    subject    TEXT NOT NULL DEFAULT '',
    detail     TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_events_at ON events (at DESC);
"""


def now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def new_id(prefix: str = "") -> str:
    raw = uuid.uuid4().hex[:16]
    return f"{prefix}{raw}" if prefix else raw


def connect(path: Path | None = None) -> sqlite3.Connection:
    conn = sqlite3.connect(str(path or CONFIG.db_path), timeout=10)
    conn.row_factory = sqlite3.Row
    conn.execute("PRAGMA journal_mode=WAL")
    conn.execute("PRAGMA foreign_keys=ON")
    conn.execute("PRAGMA busy_timeout=4000")
    return conn


def init_db(conn: sqlite3.Connection) -> None:
    conn.executescript(SCHEMA)
    row = conn.execute("SELECT value FROM meta WHERE key='schema_version'").fetchone()
    if row is None:
        conn.execute(
            "INSERT INTO meta (key, value) VALUES ('schema_version', ?)",
            (str(SCHEMA_VERSION),),
        )
    # Best-effort migrations for columns added after first schema
    for col, ddl in [
        ("config", "ALTER TABLE plugins ADD COLUMN config TEXT NOT NULL DEFAULT '{}'"),
        ("methods", "ALTER TABLE plugins ADD COLUMN methods TEXT NOT NULL DEFAULT '[]'"),
    ]:
        try:
            conn.execute(ddl)
        except sqlite3.OperationalError:
            pass

    # Migration: evidence_records became latest-state-per-resource.  Old rows are
    # append-only, so backfill any empty identity, keep only the newest record per
    # (source_type, external_id), and add the identity unique index.  Runs at most
    # usefully once; the dedupe is a no-op on a database that already upserts.
    _migrate_evidence_latest_state(conn)
    conn.commit()


def _migrate_evidence_latest_state(conn: sqlite3.Connection) -> None:
    """Collapse append-only evidence_records into latest-state-per-resource.

    Keeps the newest record for each (source_type, external_id), backfills empty
    identities so the unique index is meaningful, then creates the index.  On a
    fresh database this does essentially nothing but create the index.
    """
    # Fresh databases get a stable id for rows that have no resource key, so the
    # unique index never collides on ('', ...).
    conn.execute("""
        UPDATE evidence_records SET external_id = id
        WHERE external_id = '' OR external_id IS NULL
    """)
    # Keep only the newest record per identity (ties broken by rowid, keep the
    # most recently inserted).
    conn.execute("""
        DELETE FROM evidence_records
        WHERE id NOT IN (
            SELECT id FROM evidence_records
            GROUP BY source_type, external_id
            HAVING id = (
                SELECT id FROM evidence_records e2
                WHERE e2.source_type = evidence_records.source_type
                  AND e2.external_id = evidence_records.external_id
                ORDER BY e2.captured_at DESC, e2.rowid DESC
                LIMIT 1
            )
        )
    """)
    conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_evidence_identity "
        "ON evidence_records (source_type, external_id)"
    )


def upsert_evidence_record(conn: sqlite3.Connection, batch_id: str, source_type: str,
                          external_id: str, captured_at: str, data_json: str,
                          existing_id: str | None = None) -> str:
    """Store or refresh one evidence record in place.

    Returns the record id.  If a record already exists for
    (source_type, external_id), its data/captured_at/batch are updated rather than
    a new row appended — this is what keeps the table bounded across repeated
    collections.  Pass existing_id (from this same collect run) to preserve the
    record's stable primary key; otherwise the current row's id is reused.
    """
    existing = conn.execute(
        "SELECT id FROM evidence_records WHERE source_type=? AND external_id=?",
        (source_type, external_id),
    ).fetchone()
    if existing:
        rid = existing["id"]
        conn.execute(
            """UPDATE evidence_records
               SET batch_id=?, captured_at=?, data=? WHERE id=?""",
            (batch_id, captured_at, data_json, rid),
        )
    else:
        rid = existing_id or new_id("er")
        conn.execute(
            """INSERT INTO evidence_records
               (id, batch_id, source_type, external_id, captured_at, data)
               VALUES (?,?,?,?,?,?)""",
            (rid, batch_id, source_type, external_id, captured_at, data_json),
        )
    return rid


def jloads(value, fallback=None):
    if value is None or value == "":
        return fallback
    try:
        return json.loads(value)
    except (TypeError, json.JSONDecodeError):
        return fallback


def jdumps(value) -> str:
    return json.dumps(value, ensure_ascii=False, sort_keys=True, default=str)


def log_event(conn, kind: str, subject: str = "", detail: str = "") -> None:
    """Small audit trail of what the dashboard itself did."""
    conn.execute(
        "INSERT INTO events (id, at, kind, subject, detail) VALUES (?,?,?,?,?)",
        (new_id("ev"), now(), kind, subject, detail),
    )
    conn.commit()
