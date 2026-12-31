use serde_json::{Map, Value, json};

fn insert_all(dst: &mut Map<String, Value>, src: Value) {
    if let Value::Object(map) = src {
        for (k, v) in map {
            dst.insert(k, v);
        }
    }
}

fn paths_health_and_auth() -> Value {
    json!({
        "/healthz": {
            "get": {
                "summary": "Liveness probe",
                "responses": { "200": { "description": "Service alive" } }
            }
        },
        "/readyz": {
            "get": {
                "summary": "Database readiness probe",
                "responses": { "200": { "description": "SQLite WAL ready" }, "503": { "description": "Database unavailable" } }
            }
        },
        "/metrics": {
            "get": {
                "summary": "Prometheus text metrics",
                "responses": { "200": { "description": "Prometheus exposition format" } }
            }
        },
        "/v1/auth/status": {
            "get": {
                "summary": "Check whether initial admin account has been bootstrapped",
                "responses": {
                    "200": {
                        "description": "Bootstrap status",
                        "content": { "application/json": { "schema": { "$ref": "#/components/schemas/AuthStatus" } } }
                    }
                }
            }
        },
        "/v1/auth/bootstrap": {
            "post": {
                "summary": "Create initial organization, default entity, and admin user",
                "requestBody": { "required": true, "content": { "application/json": { "schema": { "type": "object", "required": ["org_name", "entity_name", "admin_email", "admin_name", "admin_password"], "properties": { "org_name": { "type": "string" }, "entity_name": { "type": "string" }, "industry": { "type": "string", "description": "Shown on reports; editable later in Settings" }, "country": { "type": "string", "description": "Two-letter country code such as IN, AE or US; defaults to IN for older clients and is editable later in Settings" }, "focus_framework": { "type": ["string", "null"] }, "admin_email": { "type": "string" }, "admin_name": { "type": "string" }, "admin_password": { "type": "string" } } } } } },
                "responses": {
                    "201": { "description": "Bootstrapped", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/LoginResponse" } } } },
                    "409": { "description": "Already bootstrapped" }
                }
            }
        },
        "/v1/auth/login": {
            "post": {
                "summary": "Authenticate user with email and password. The session token is returned only in the HttpOnly session cookie, never in the response body",
                "responses": {
                    "200": { "description": "Session issued", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/LoginResponse" } } } },
                    "401": { "description": "Invalid credentials" },
                    "429": { "description": "Rate limited" }
                }
            }
        },
        "/v1/auth/logout": {
            "post": {
                "summary": "Revoke current session JWT and clear session cookie",
                "responses": { "200": { "description": "Logged out" } }
            }
        },
        "/v1/auth/change-password": {
            "post": {
                "summary": "Rotate current user password and revoke every other session",
                "responses": { "200": { "description": "Password updated", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/LoginResponse" } } } } }
            }
        },
        "/v1/auth/me": {
            "get": {
                "summary": "Fetch authenticated user profile, including session_expires_at so the dashboard can warn before the session ends",
                "responses": { "200": { "description": "Current user", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/User" } } } } }
            }
        },
        "/v1/auth/sessions": {
            "get": {
                "summary": "List this user's live sign-in sessions, marking the current one",
                "responses": { "200": { "description": "Sessions", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/SessionList" } } } } }
            }
        },
        "/v1/auth/sessions/revoke-all": {
            "post": {
                "summary": "Sign out everywhere: revoke every session for this user, including the current one",
                "responses": { "200": { "description": "All sessions revoked and session cookie cleared" } }
            }
        },
        "/v1/auth/sessions/{id}": {
            "delete": {
                "summary": "Revoke one of this user's sessions by id",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Session revoked" }, "404": { "description": "Session not found" } }
            }
        },
        "/v1/organization": {
            "get": {
                "summary": "Fetch organisation details shown on reports",
                "responses": { "200": { "description": "Organisation profile", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/OrganizationProfile" } } } } }
            },
            "put": {
                "summary": "Correct organisation name, entity name, industry and country after setup (admin only)",
                "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/OrganizationProfile" } } } },
                "responses": {
                    "200": { "description": "Updated organisation profile", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/OrganizationProfile" } } } },
                    "400": { "description": "Empty name or industry, or country is not a two-letter code" },
                    "403": { "description": "Admin role required" }
                }
            }
        },
        "/v1/users": {
            "get": {
                "summary": "List organization users",
                "responses": { "200": { "description": "Users", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/User" } } } } } }
            },
            "post": {
                "summary": "Create organization user (admin)",
                "responses": { "201": { "description": "Created user", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/User" } } } } }
            }
        },
        "/v1/users/{id}": {
            "patch": {
                "summary": "Update user role or active flag (admin)",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Updated user", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/User" } } } } }
            }
        }
    })
}

fn paths_overview_and_plugins() -> Value {
    json!({
        "/v1/overview": {
            "get": {
                "summary": "Posture overview for active tenant scope",
                "responses": { "200": { "description": "Overview", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Overview" } } } } }
            }
        },
        "/v1/overview/focus-framework": {
            "put": {
                "summary": "Choose or clear the focus framework whose posture headlines the dashboard (admin only)",
                "requestBody": { "required": true, "content": { "application/json": { "schema": { "type": "object", "properties": { "framework": { "type": ["string", "null"], "description": "Framework name, or null to clear" } } } } } },
                "responses": {
                    "200": { "description": "Focus framework saved", "content": { "application/json": { "schema": { "type": "object", "properties": { "focus_framework": { "type": ["string", "null"] } } } } } },
                    "400": { "description": "Unknown or unassigned framework" },
                    "403": { "description": "Admin role required" }
                }
            }
        },
        "/v1/frameworks": {
            "get": {
                "summary": "Framework summaries",
                "responses": { "200": { "description": "Frameworks", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/FrameworkSummary" } } } } } }
            }
        },
        "/v1/posture/history": {
            "get": {
                "summary": "Daily posture per framework for the active tenant scope",
                "parameters": [
                    { "name": "from", "in": "query", "required": false, "description": "First day, inclusive (YYYY-MM-DD). Defaults to 30 days ending at 'to'.", "schema": { "type": "string", "format": "date" } },
                    { "name": "to", "in": "query", "required": false, "description": "Last day, inclusive (YYYY-MM-DD, UTC). Defaults to today.", "schema": { "type": "string", "format": "date" } },
                    { "name": "framework", "in": "query", "required": false, "schema": { "type": "string" } }
                ],
                "responses": {
                    "200": { "description": "Posture history", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PostureHistory" } } } },
                    "400": { "description": "Invalid date or range" }
                }
            }
        },
        "/v1/controls": {
            "get": {
                "summary": "List compliance controls (one page; filters and search apply across the whole catalogue before paging)",
                "parameters": [{"name": "framework", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "severity", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "category", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "requirement", "in": "query", "required": false, "schema": {"type": "string"}, "description": "Evidence requirement; empty selects controls with none"}, {"name": "search", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "limit", "in": "query", "required": false, "description": "Page size, default 50, clamped to 1..100", "schema": {"type": "integer", "default": 50}}, {"name": "per_page", "in": "query", "required": false, "description": "Alias for limit", "schema": {"type": "integer"}}, {"name": "offset", "in": "query", "required": false, "description": "Rows to skip", "schema": {"type": "integer", "default": 0}}, {"name": "page", "in": "query", "required": false, "description": "1-based page number (alternative to offset)", "schema": {"type": "integer", "minimum": 1}}, {"name": "sort", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "order", "in": "query", "required": false, "schema": {"type": "string", "enum": ["asc", "desc"]}}],
                "responses": { "200": { "description": "One page of controls; X-Total-Count carries the full matching total. Supports gzip and ETag revalidation (private, no-cache).", "headers": {"X-Total-Count": {"description": "Rows matching the filters across the whole dataset", "schema": {"type": "integer"}}, "X-Limit": {"description": "Page size used", "schema": {"type": "integer"}}, "X-Offset": {"description": "Rows skipped", "schema": {"type": "integer"}}, "X-Total-Pages": {"description": "Pages at this page size", "schema": {"type": "integer"}}}, "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/Control" } } } } } }
            }
        },
        "/v1/controls/summary": {
            "get": {
                "summary": "Controls aggregates (totals, framework counts, evidence-requirement coverage) for the same filters as GET /v1/controls",
                "parameters": [{"name": "framework", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "severity", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "category", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "requirement", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "search", "in": "query", "required": false, "schema": {"type": "string"}}],
                "responses": { "200": { "description": "Controls summary", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ControlsSummary" } } } } }
            }
        },
        "/v1/controls/{control_id}": {
            "get": {
                "summary": "Get control by ID",
                "parameters": [{ "name": "control_id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Control", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Control" } } } } }
            }
        },

        "/v1/controls/{control_id}/evidence-guidance": {
            "get": {
                "summary": "Which evidence is missing for a control and what provides it (unevaluated is unknown, not failing)",
                "parameters": [{ "name": "control_id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Evidence guidance", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ControlEvidenceGuidance" } } } } }
            }
        },
        "/v1/setup/first-evidence": {
            "get": {
                "summary": "Guided first-evidence setup checklist for a framework: bundled local collector, manual uploads, then the specific connector per evidence type",
                "parameters": [{ "name": "framework", "in": "query", "required": false, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "First-evidence checklist", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/FirstEvidenceChecklist" } } } } }
            }
        },
        "/v1/setup/local-collector/collect": {
            "post": {
                "summary": "Run the bundled local-system reference collector (single-host detected facts), persist evidence and re-evaluate",
                "responses": { "200": { "description": "Collected records and evaluation counts" } }
            }
        },
        "/v1/common-controls": {
            "get": {
                "summary": "List common controls with status, coverage and posture",
                "parameters": [
                    { "name": "category", "in": "query", "required": false, "schema": { "type": "string" } },
                    { "name": "status", "in": "query", "required": false, "schema": { "type": "string", "enum": ["pass", "fail", "partial", "unknown"] } },
                    { "name": "framework", "in": "query", "required": false, "schema": { "type": "string" } },
                    { "name": "q", "in": "query", "required": false, "description": "Search id and title", "schema": { "type": "string" } }
                ],
                "responses": {
                    "200": { "description": "Common controls", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CommonControlList" } } } },
                    "400": { "description": "Invalid status filter" }
                }
            }
        },
        "/v1/common-controls/posture": {
            "get": {
                "summary": "Overall common-control posture plus per-framework coverage and posture",
                "responses": { "200": { "description": "Common control posture", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CommonControlPostureResponse" } } } } }
            }
        },
        "/v1/common-controls/{id}": {
            "get": {
                "summary": "Get one common control with its mapped framework requirements",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": {
                    "200": { "description": "Common control detail", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CommonControlDetail" } } } },
                    "404": { "description": "Common control not found" }
                }
            }
        },
        "/v1/marketplace": {
            "get": {
                "summary": "Fetch Sampati Plugin Marketplace index (verified & commit-pinned unverified listings)",
                "responses": { "200": { "description": "Marketplace index" } }
            }
        },
        "/v1/marketplace/install": {
            "post": {
                "summary": "Verify SHA-256 + pinned commit SHA and install a Marketplace plugin persistently (admin)",
                "responses": { "201": { "description": "Installed Marketplace plugin" } }
            }
        },
        "/v1/plugins/catalog": {
            "get": {
                "summary": "List discovered platform and compliance plugin manifests plus installation metadata",
                "responses": { "200": { "description": "Plugin catalog" } }
            }
        },
        "/v1/applicability/packs": {
            "get": {
                "summary": "Scope each installed compliance pack declares in its applicability sidecar",
                "responses": { "200": { "description": "Pack applicability", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PackApplicabilityList" } } } } }
            }
        },
        "/v1/plugins/catalog/{plugin_id}": {
            "patch": {
                "summary": "Enable or disable an installed platform or compliance plugin persistently (admin)",
                "parameters": [{ "name": "plugin_id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Updated plugin state" } }
            },
            "delete": {
                "summary": "Uninstall and remove a plugin package persistently from disk and database (admin)",
                "parameters": [{ "name": "plugin_id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Uninstalled summary" } }
            }
        },
        "/v1/plugins/installed": {
            "get": {
                "summary": "List installed plugin records with persistence source and status",
                "responses": { "200": { "description": "Installed plugins" } }
            }
        },
        "/v1/plugins/install": {
            "post": {
                "summary": "Install a platform or compliance plugin package archive (.tar.gz, .tgz, .zip) persistently (admin)",
                "responses": { "201": { "description": "Installed plugin" } }
            }
        },
        "/v1/plugins/install-yaml": {
            "post": {
                "summary": "Install a declarative YAML compliance pack persistently (admin)",
                "responses": { "201": { "description": "Installed YAML compliance pack" } }
            }
        },
        "/v1/plugins/sync": {
            "post": {
                "summary": "Discover plugins from directory and reconcile controls and law chunks (admin)",
                "responses": { "200": { "description": "Sync summary" } }
            }
        },
        "/v1/plugins/instances": {
            "get": {
                "summary": "List configured platform plugin instances",
                "responses": { "200": { "description": "Instances", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/PluginInstance" } } } } } }
            },
            "post": {
                "summary": "Create platform plugin instance (admin)",
                "responses": { "201": { "description": "Created instance", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PluginInstance" } } } } }
            }
        },
        "/v1/plugins/instances/{id}": {
            "patch": {
                "summary": "Update plugin instance (admin)",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Updated instance", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PluginInstance" } } } } }
            },
            "delete": {
                "summary": "Delete plugin instance and owned secrets (admin)",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "204": { "description": "Deleted" } }
            }
        },
        "/v1/plugins/instances/{id}/rotate-secret": {
            "post": {
                "summary": "Rotate encrypted secret field on plugin instance (admin)",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Rotated", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PluginInstance" } } } } }
            }
        },
        "/v1/plugins/instances/{id}/test": {
            "post": {
                "summary": "Run health_check against isolated plugin subprocess (editor)",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Health check result" } }
            }
        },
        "/v1/plugins/instances/{id}/collect": {
            "post": {
                "summary": "Collect evidence via isolated plugin subprocess synchronously or queued (editor)",
                "parameters": [
                    { "name": "id", "in": "path", "required": true, "schema": { "type": "string" } },
                    { "name": "mode", "in": "query", "required": false, "schema": { "type": "string", "enum": ["auto", "sync", "queue"] } }
                ],
                "responses": { "200": { "description": "Collection job outcome" } }
            }
        }
    })
}

fn paths_evidence_findings_ai() -> Value {
    json!({
        "/v1/evidence": {
            "get": {
                "summary": "List immutable evidence records (one page; filtering happens before the limit, older evidence is reachable via offset/page)",
                "parameters": [{"name": "evidence_type", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "resource_id", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "collection_status", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "search", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "limit", "in": "query", "required": false, "description": "Page size, default 50, clamped to 1..500", "schema": {"type": "integer", "default": 50}}, {"name": "per_page", "in": "query", "required": false, "description": "Alias for limit", "schema": {"type": "integer"}}, {"name": "offset", "in": "query", "required": false, "description": "Rows to skip", "schema": {"type": "integer", "default": 0}}, {"name": "page", "in": "query", "required": false, "description": "1-based page number (alternative to offset)", "schema": {"type": "integer", "minimum": 1}}, {"name": "sort", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "order", "in": "query", "required": false, "schema": {"type": "string", "enum": ["asc", "desc"]}}],
                "responses": { "200": { "description": "One page of evidence; X-Total-Count carries the full matching total. Supports gzip and ETag revalidation (private, no-cache).", "headers": {"X-Total-Count": {"description": "Rows matching the filters across the whole dataset", "schema": {"type": "integer"}}, "X-Limit": {"description": "Page size used", "schema": {"type": "integer"}}, "X-Offset": {"description": "Rows skipped", "schema": {"type": "integer"}}, "X-Total-Pages": {"description": "Pages at this page size", "schema": {"type": "integer"}}}, "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/EvidenceRecord" } } } } } }
            }
        },
        "/v1/evidence/{id}": {
            "get": {
                "summary": "Get immutable evidence record by ID",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Evidence record", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/EvidenceRecord" } } } } }
            }
        },
        "/v1/evidence/manual": {
            "get": {
                "summary": "List manual evidence attestations and uploads (one page)",
                "parameters": [{"name": "control_id", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "common_control_id", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "search", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "limit", "in": "query", "required": false, "description": "Page size, default 50, clamped to 1..500", "schema": {"type": "integer", "default": 50}}, {"name": "per_page", "in": "query", "required": false, "description": "Alias for limit", "schema": {"type": "integer"}}, {"name": "offset", "in": "query", "required": false, "description": "Rows to skip", "schema": {"type": "integer", "default": 0}}, {"name": "page", "in": "query", "required": false, "description": "1-based page number (alternative to offset)", "schema": {"type": "integer", "minimum": 1}}, {"name": "sort", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "order", "in": "query", "required": false, "schema": {"type": "string", "enum": ["asc", "desc"]}}],
                "responses": { "200": { "description": "One page of manual evidence; X-Total-Count carries the full matching total. Supports gzip and ETag revalidation (private, no-cache).", "headers": {"X-Total-Count": {"description": "Rows matching the filters across the whole dataset", "schema": {"type": "integer"}}, "X-Limit": {"description": "Page size used", "schema": {"type": "integer"}}, "X-Offset": {"description": "Rows skipped", "schema": {"type": "integer"}}, "X-Total-Pages": {"description": "Pages at this page size", "schema": {"type": "integer"}}}, "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/ManualEvidence" } } } } } }
            },
            "post": {
                "summary": "Create manual attestation record (editor). Attestation and a future expiry (max one year, or the control review interval) are required; the control must exist in the stated framework and accept manual evidence",
                "responses": { "201": { "description": "Created", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ManualEvidence" } } } } }
            }
        },
        "/v1/evidence/manual/upload": {
            "post": {
                "summary": "Upload manual evidence file with SHA-256 verification (editor). Form fields attestation and expires_at are required, as for the JSON create",
                "responses": { "201": { "description": "Uploaded", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ManualEvidence" } } } } }
            }
        },
        "/v1/evidence/manual/{id}/download": {
            "get": {
                "summary": "Download uploaded manual evidence file",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "File download" } }
            }
        },
        "/v1/findings": {
            "get": {
                "summary": "List filtered compliance findings (one page; filters, search and sort apply across the whole dataset before paging)",
                "parameters": [{"name": "status", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "severity", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "framework", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "owner_user_id", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "search", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "limit", "in": "query", "required": false, "description": "Page size, default 50, clamped to 1..100", "schema": {"type": "integer", "default": 50}}, {"name": "per_page", "in": "query", "required": false, "description": "Alias for limit", "schema": {"type": "integer"}}, {"name": "offset", "in": "query", "required": false, "description": "Rows to skip", "schema": {"type": "integer", "default": 0}}, {"name": "page", "in": "query", "required": false, "description": "1-based page number (alternative to offset)", "schema": {"type": "integer", "minimum": 1}}, {"name": "sort", "in": "query", "required": false, "schema": {"type": "string"}}, {"name": "order", "in": "query", "required": false, "schema": {"type": "string", "enum": ["asc", "desc"]}}],
                "responses": { "200": { "description": "One page of findings; X-Total-Count carries the full matching total. Supports gzip and ETag revalidation (private, no-cache).", "headers": {"X-Total-Count": {"description": "Rows matching the filters across the whole dataset", "schema": {"type": "integer"}}, "X-Limit": {"description": "Page size used", "schema": {"type": "integer"}}, "X-Offset": {"description": "Rows skipped", "schema": {"type": "integer"}}, "X-Total-Pages": {"description": "Pages at this page size", "schema": {"type": "integer"}}}, "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/Finding" } } } } }, "400": { "description": "Invalid sort, order or page" } }
            }
        },
        "/v1/findings/evaluate": {
            "post": {
                "summary": "Evaluate all synced controls deterministically (editor)",
                "responses": { "200": { "description": "Evaluation summary" } }
            }
        },
        "/v1/findings/{id}": {
            "get": {
                "summary": "Get finding with history, linked evidence, and citations",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Finding detail", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/FindingDetail" } } } } }
            },
            "patch": {
                "summary": "Update finding owner or triage note (editor)",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Updated finding", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Finding" } } } } }
            }
        },
        "/v1/findings/{id}/recheck": {
            "post": {
                "summary": "Re-run deterministic control check for finding (editor)",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Updated finding detail", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/FindingDetail" } } } } }
            }
        },
        "/v1/exports": {
            "get": {
                "summary": "List generated exports",
                "responses": { "200": { "description": "Exports", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/ExportRecord" } } } } } }
            },
            "post": {
                "summary": "Generate CSV, JSON, or PDF compliance report with SHA-256 checksum",
                "responses": { "201": { "description": "Created export", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ExportRecord" } } } } }
            }
        },
        "/v1/exports/preview": {
            "post": {
                "summary": "Preview what an export scope would contain without generating it",
                "responses": { "200": { "description": "Export preview with row counts, readiness and sample rows" }, "400": { "description": "Unknown framework or status" } }
            }
        },
        "/v1/exports/{id}": {
            "delete": {
                "summary": "Delete a stored export before it expires",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "204": { "description": "Export deleted" } }
            }
        },
        "/v1/exports/{id}/download": {
            "get": {
                "summary": "Download generated export report",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Export file" } }
            }
        },
        "/v1/jobs": {
            "get": {
                "summary": "List background job runs",
                "responses": { "200": { "description": "Jobs", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/JobRun" } } } } } }
            }
        },
        "/v1/audit-events": {
            "get": {
                "summary": "List immutable audit trail events",
                "responses": { "200": { "description": "Audit events", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/AuditEvent" } } } } } }
            }
        },
        "/v1/ai/status": {
            "get": {
                "summary": "Get AI provider status",
                "responses": { "200": { "description": "AI status", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/AIStatus" } } } } }
            }
        },
        "/v1/ai/config": {
            "put": {
                "summary": "Update AI provider configuration with encrypted API key (admin)",
                "responses": { "200": { "description": "Updated AI status", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/AIStatus" } } } } }
            }
        },
        "/v1/ai/redact-preview": {
            "post": {
                "summary": "Preview Indian PII redaction (Aadhaar Verhoeff, PAN, GSTIN, Email, Phone)",
                "responses": { "200": { "description": "Redaction preview" } }
            }
        },
        "/v1/ai/explain-finding/{id}": {
            "post": {
                "summary": "Generate assistive grounded explanation of a finding",
                "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "responses": { "200": { "description": "Explanation", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ExplainFindingResponse" } } } } }
            }
        },
        "/v1/ai/suggest-mappings": {
            "post": {
                "summary": "Suggest control mappings from redacted policy text",
                "responses": { "200": { "description": "Suggestions", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/MappingSuggestionResponse" } } } } }
            }
        }
    })
}

fn schemas_identity_and_posture() -> Value {
    json!({
        "AuthStatus": {
            "type": "object",
            "required": ["bootstrapped", "edition"],
            "properties": {
                "bootstrapped": { "type": "boolean" },
                "edition": { "type": "string" },
                "capabilities": { "type": "object", "additionalProperties": true },
                "workspace": { "type": "string", "enum": ["primary", "demo"] },
                "demo_available": { "type": "boolean" },
                "available_frameworks": { "type": "array", "items": { "type": "string" }, "description": "Installed framework names, for the setup focus-framework picker" }
            }
        },
        "User": {
            "type": "object",
            "required": ["id", "org_id", "default_entity_id", "email", "full_name", "role", "is_active", "created_at"],
            "properties": {
                "id": { "type": "string" },
                "org_id": { "type": "string" },
                "default_entity_id": { "type": "string" },
                "email": { "type": "string" },
                "full_name": { "type": "string" },
                "role": { "type": "string", "enum": ["admin", "editor", "viewer"] },
                "is_active": { "type": "boolean" },
                "last_login_at": { "type": ["string", "null"] },
                "created_at": { "type": "string" },
                "session_expires_at": { "type": "string", "format": "date-time", "description": "When the current session ends; present on GET /v1/auth/me only" }
            }
        },
        "OrganizationProfile": {
            "type": "object",
            "required": ["org_name", "entity_name", "industry", "country"],
            "properties": {
                "org_name": { "type": "string" },
                "entity_name": { "type": "string" },
                "industry": { "type": "string" },
                "country": { "type": "string", "description": "Two-letter country code such as IN, AE or US" }
            }
        },
        "LoginResponse": {
            "type": "object",
            "description": "The session token travels only in the HttpOnly session cookie (Set-Cookie), never in this body.",
            "required": ["user"],
            "properties": {
                "session_expires_at": { "type": "string", "format": "date-time", "description": "When the issued session ends, so the dashboard can warn before expiry" },
                "user": { "$ref": "#/components/schemas/User" }
            }
        },
        "SessionList": {
            "type": "object",
            "required": ["sessions"],
            "properties": {
                "sessions": { "type": "array", "items": { "$ref": "#/components/schemas/SessionInfo" } }
            }
        },
        "SessionInfo": {
            "type": "object",
            "required": ["id", "current", "created_at", "last_seen_at", "expires_at"],
            "properties": {
                "id": { "type": "string" },
                "current": { "type": "boolean" },
                "client_ip": { "type": ["string", "null"] },
                "user_agent": { "type": ["string", "null"] },
                "created_at": { "type": "string", "format": "date-time" },
                "last_seen_at": { "type": "string", "format": "date-time" },
                "expires_at": { "type": "string", "format": "date-time" }
            }
        },
        "AuditEvent": {
            "type": "object",
            "required": ["id", "org_id", "actor", "action", "target", "metadata_json", "at"],
            "properties": {
                "id": { "type": "string" },
                "org_id": { "type": "string" },
                "entity_id": { "type": ["string", "null"] },
                "actor": { "type": "string" },
                "action": { "type": "string" },
                "target": { "type": "string" },
                "metadata_json": { "type": "object" },
                "at": { "type": "string" }
            }
        },
        "FrameworkSummary": {
            "type": "object",
            "required": ["framework", "framework_version", "control_count", "pass_count", "fail_count", "partial_count", "unknown_count", "posture_score"],
            "properties": {
                "framework": { "type": "string" },
                "framework_version": { "type": "string" },
                "control_count": { "type": "integer" },
                "pass_count": { "type": "integer" },
                "fail_count": { "type": "integer" },
                "partial_count": { "type": "integer" },
                "unknown_count": { "type": "integer" },
                "posture_score": { "type": "number" }
            }
        },
        "PostureHistoryPoint": {
            "type": "object",
            "required": ["date", "framework", "framework_version", "control_count", "pass_count", "fail_count", "partial_count", "unknown_count", "posture_score"],
            "properties": {
                "date": { "type": "string", "format": "date" },
                "framework": { "type": "string" },
                "framework_version": { "type": "string" },
                "control_count": { "type": "integer" },
                "pass_count": { "type": "integer" },
                "fail_count": { "type": "integer" },
                "partial_count": { "type": "integer" },
                "unknown_count": { "type": "integer" },
                "posture_score": { "type": "number" }
            }
        },
        "OverallPosturePoint": {
            "type": "object",
            "required": ["date", "control_count", "pass_count", "posture_score"],
            "properties": {
                "date": { "type": "string", "format": "date" },
                "control_count": { "type": "integer" },
                "pass_count": { "type": "integer" },
                "posture_score": { "type": "number" }
            }
        },
        "PostureHistory": {
            "type": "object",
            "required": ["from", "to", "frameworks", "points", "overall"],
            "properties": {
                "from": { "type": "string", "format": "date" },
                "to": { "type": "string", "format": "date" },
                "frameworks": { "type": "array", "items": { "type": "string" } },
                "points": { "type": "array", "items": { "$ref": "#/components/schemas/PostureHistoryPoint" } },
                "overall": { "type": "array", "items": { "$ref": "#/components/schemas/OverallPosturePoint" } }
            }
        },
        "PackScope": {
            "type": "object",
            "required": ["basis", "jurisdictions", "entity_types", "sectors", "roles", "data_types", "size_threshold", "triggers", "exclusions"],
            "properties": {
                "basis": { "type": "string" },
                "jurisdictions": { "type": "array", "items": { "type": "string" } },
                "entity_types": { "type": "array", "items": { "type": "string" } },
                "sectors": { "type": "array", "items": { "type": "string" } },
                "roles": { "type": "array", "items": { "type": "string" } },
                "data_types": { "type": "array", "items": { "type": "string" } },
                "size_threshold": { "type": "string" },
                "triggers": { "type": "array", "items": { "type": "string" } },
                "exclusions": { "type": "array", "items": { "type": "string" } }
            }
        },
        "PackApplicability": {
            "type": "object",
            "required": ["plugin_id", "name", "framework", "framework_version", "control_count", "scope"],
            "properties": {
                "plugin_id": { "type": "string" },
                "name": { "type": "string" },
                "framework": { "type": "string" },
                "framework_version": { "type": "string" },
                "control_count": { "type": "integer" },
                "scope": { "oneOf": [{ "$ref": "#/components/schemas/PackScope" }, { "type": "null" }] }
            }
        },
        "PackApplicabilityList": {
            "type": "object",
            "required": ["packs"],
            "properties": {
                "packs": { "type": "array", "items": { "$ref": "#/components/schemas/PackApplicability" } }
            }
        },

        "Overview": {
            "type": "object",
            "required": ["organization_name", "entity_name", "edition", "overall_posture_score", "focus_framework", "headline_framework", "headline_posture_score", "headline_pass_count", "headline_total_controls", "headline_evaluated_controls", "headline_state", "has_evidence", "total_controls", "total_findings", "status_counts", "severity_counts", "plugin_counts", "frameworks", "common_control_posture", "recent_audit_events", "next_actions"],
            "properties": {
                "organization_name": { "type": "string" },
                "entity_name": { "type": "string" },
                "edition": { "type": "string" },
                "overall_posture_score": { "type": "number" },
                "focus_framework": { "type": ["string", "null"] },
                "headline_framework": { "type": ["string", "null"] },
                "headline_posture_score": { "type": "number" },
                "headline_pass_count": { "type": "integer" },
                "headline_total_controls": { "type": "integer" },
                "headline_evaluated_controls": { "type": "integer" },
                "headline_state": { "type": "string", "enum": ["not_evaluated", "evaluated"] },
                "has_evidence": { "type": "boolean" },
                "total_controls": { "type": "integer" },
                "total_findings": { "type": "integer" },
                "status_counts": { "type": "object", "additionalProperties": { "type": "integer" } },
                "severity_counts": { "type": "object", "additionalProperties": { "type": "integer" } },
                "plugin_counts": { "type": "object", "additionalProperties": { "type": "integer" } },
                "frameworks": { "type": "array", "items": { "$ref": "#/components/schemas/FrameworkSummary" } },
                "common_control_posture": { "$ref": "#/components/schemas/CommonControlOverview" },
                "recent_audit_events": { "type": "array", "items": { "$ref": "#/components/schemas/AuditEvent" } },
                "next_actions": { "type": "array", "items": { "$ref": "#/components/schemas/NextAction" } }
            }
        },
        "NextAction": {
            "type": "object",
            "required": ["kind", "title", "detail", "control_id", "expires_at", "days_until_expiry"],
            "properties": {
                "kind": { "type": "string" },
                "title": { "type": "string" },
                "detail": { "type": "string" },
                "control_id": { "type": "string" },
                "expires_at": { "type": ["string", "null"] },
                "days_until_expiry": { "type": ["integer", "null"] }
            }
        }
    })
}

fn schemas_common_controls() -> Value {
    json!({
        "CommonControlSummary": {
            "type": "object",
            "required": ["id", "title", "category", "description", "evidence_types", "owner_role_hint", "review_interval_days", "version", "definition_status", "status", "reason", "evidence_ids", "last_seen", "mapped_control_count", "covers_count", "framework_count", "frameworks", "mapping_type_counts", "evidence_freshness", "manual_evidence", "mapped_controls"],
            "properties": {
                "id": { "type": "string" },
                "title": { "type": "string" },
                "category": { "type": "string" },
                "description": { "type": "string" },
                "evidence_types": { "type": "array", "items": { "type": "string" } },
                "owner_role_hint": { "type": "string" },
                "review_interval_days": { "type": "integer" },
                "version": { "type": "integer" },
                "definition_status": { "type": "string", "enum": ["active", "deprecated"] },
                "status": { "type": "string", "enum": ["pass", "fail", "partial", "unknown"] },
                "reason": { "type": "string" },
                "evidence_ids": { "type": "array", "items": { "type": "string" } },
                "last_seen": { "type": ["string", "null"] },
                "mapped_control_count": { "type": "integer" },
                "covers_count": { "type": "integer" },
                "framework_count": { "type": "integer" },
                "frameworks": { "type": "array", "items": { "type": "string" } },
                "mapping_type_counts": { "type": "object", "additionalProperties": { "type": "integer" } },
                "evidence_freshness": { "type": ["object", "null"], "additionalProperties": true },
                "manual_evidence": { "type": ["object", "null"], "additionalProperties": true },
                "mapped_controls": { "type": "array", "items": { "$ref": "#/components/schemas/MappedControl" } }
            }
        },
        "CommonControlPosture": {
            "type": "object",
            "required": ["total", "pass_count", "fail_count", "partial_count", "unknown_count", "posture_score"],
            "properties": {
                "total": { "type": "integer" },
                "pass_count": { "type": "integer" },
                "fail_count": { "type": "integer" },
                "partial_count": { "type": "integer" },
                "unknown_count": { "type": "integer" },
                "posture_score": { "type": "number" }
            }
        },
        "CommonControlCoverage": {
            "type": "object",
            "required": ["total_controls", "mapped_controls", "unmapped_controls", "coverage_percent", "common_controls", "mappings", "mappings_by_type"],
            "properties": {
                "total_controls": { "type": "integer" },
                "mapped_controls": { "type": "integer" },
                "unmapped_controls": { "type": "integer" },
                "coverage_percent": { "type": "number" },
                "common_controls": { "type": "integer" },
                "mappings": { "type": "integer" },
                "mappings_by_type": { "type": "object", "additionalProperties": { "type": "integer" } },
            }
        },
        "FrameworkCoverage": {
            "type": "object",
            "required": ["framework", "framework_version", "total_controls", "mapped_controls", "unmapped_controls", "coverage_percent", "pass_count", "fail_count", "partial_count", "unknown_count", "posture_score"],
            "properties": {
                "framework": { "type": "string" },
                "framework_version": { "type": "string" },
                "total_controls": { "type": "integer" },
                "mapped_controls": { "type": "integer" },
                "unmapped_controls": { "type": "integer" },
                "coverage_percent": { "type": "number" },
                "pass_count": { "type": "integer" },
                "fail_count": { "type": "integer" },
                "partial_count": { "type": "integer" },
                "unknown_count": { "type": "integer" },
                "posture_score": { "type": "number" }
            }
        },
        "CommonControlList": {
            "type": "object",
            "required": ["common_controls", "posture", "coverage"],
            "properties": {
                "common_controls": { "type": "array", "items": { "$ref": "#/components/schemas/CommonControlSummary" } },
                "posture": { "$ref": "#/components/schemas/CommonControlPosture" },
                "coverage": { "$ref": "#/components/schemas/CommonControlCoverage" }
            }
        },
        "MappedControl": {
            "type": "object",
            "required": ["pack", "framework", "framework_version", "control_id", "title", "severity", "mapping_type", "confidence", "source", "delta", "finding_status", "status"],
            "properties": {
                "pack": { "type": "string" },
                "framework": { "type": "string" },
                "framework_version": { "type": "string" },
                "control_id": { "type": "string" },
                "title": { "type": ["string", "null"] },
                "severity": { "type": ["string", "null"] },
                "mapping_type": { "type": "string", "enum": ["equivalent", "subset", "superset", "related"] },
                "confidence": { "type": "string", "enum": ["high", "medium", "low"] },
                "source": { "type": "string" },
                "delta": { "type": ["object", "null"], "additionalProperties": true },
                "finding_status": { "type": ["string", "null"], "enum": ["pass", "fail", "partial", "unknown", null] },
                "status": { "type": ["string", "null"], "enum": ["pass", "fail", "partial", "unknown", null] }
            }
        },
        "CommonControlDetail": {
            "type": "object",
            "required": ["common_control", "mapped_controls", "coverage"],
            "properties": {
                "common_control": { "$ref": "#/components/schemas/CommonControlSummary" },
                "mapped_controls": { "type": "array", "items": { "$ref": "#/components/schemas/MappedControl" } },
                "coverage": { "$ref": "#/components/schemas/CommonControlCoverage" }
            }
        },
        "CommonControlPostureResponse": {
            "type": "object",
            "required": ["overall", "frameworks", "coverage"],
            "properties": {
                "overall": { "$ref": "#/components/schemas/CommonControlPosture" },
                "frameworks": { "type": "array", "items": { "$ref": "#/components/schemas/FrameworkCoverage" } },
                "coverage": { "$ref": "#/components/schemas/CommonControlCoverage" }
            }
        },
        "CommonControlOverview": {
            "type": "object",
            "required": ["total", "pass_count", "fail_count", "partial_count", "unknown_count", "posture_score", "mapped_controls", "total_controls", "coverage_percent"],
            "properties": {
                "total": { "type": "integer" },
                "pass_count": { "type": "integer" },
                "fail_count": { "type": "integer" },
                "partial_count": { "type": "integer" },
                "unknown_count": { "type": "integer" },
                "posture_score": { "type": "number" },
                "mapped_controls": { "type": "integer" },
                "total_controls": { "type": "integer" },
                "coverage_percent": { "type": "number" }
            }
        }
    })
}

fn schemas_plugins_and_findings() -> Value {
    json!({
        "PluginInstance": {
            "type": "object",
            "required": ["id", "org_id", "entity_id", "plugin_id", "plugin_version", "display_name", "config", "configured_secret_fields", "status", "enabled", "created_at", "updated_at"],
            "properties": {
                "id": { "type": "string" },
                "org_id": { "type": "string" },
                "entity_id": { "type": "string" },
                "plugin_id": { "type": "string" },
                "plugin_version": { "type": "string" },
                "display_name": { "type": "string" },
                "config": { "type": "object" },
                "configured_secret_fields": { "type": "array", "items": { "type": "string" } },
                "schedule_cron": { "type": ["string", "null"] },
                "status": { "type": "string" },
                "last_error": { "type": ["string", "null"] },
                "last_health_check_at": { "type": ["string", "null"] },
                "last_collected_at": { "type": ["string", "null"] },
                "enabled": { "type": "boolean" },
                "created_at": { "type": "string" },
                "updated_at": { "type": "string" }
            }
        },
        "ControlsSummary": {
            "type": "object",
            "required": ["total", "frameworks", "requirements", "requirement_coverage", "distinct_frameworks", "distinct_requirements", "shared_requirements", "controls_on_shared_requirements"],
            "properties": {
                "total": { "type": "integer" },
                "frameworks": { "type": "array", "items": { "$ref": "#/components/schemas/FrameworkCount" } },
                "requirements": { "type": "array", "items": { "$ref": "#/components/schemas/RequirementCoverage" } },
                "requirement_coverage": { "type": "array", "items": { "$ref": "#/components/schemas/RequirementCoverage" } },
                "distinct_frameworks": { "type": "integer" },
                "distinct_requirements": { "type": "integer" },
                "shared_requirements": { "type": "integer" },
                "controls_on_shared_requirements": { "type": "integer" }
            }
        },
        "FrameworkCount": {
            "type": "object",
            "required": ["framework", "count"],
            "properties": { "framework": { "type": "string" }, "count": { "type": "integer" } }
        },
        "RequirementCoverage": {
            "type": "object",
            "required": ["requirement", "control_count", "frameworks"],
            "properties": {
                "requirement": { "type": "string" },
                "control_count": { "type": "integer" },
                "frameworks": { "type": "array", "items": { "$ref": "#/components/schemas/FrameworkCount" } }
            }
        },
        "Control": {
            "type": "object",
            "required": ["id", "plugin_id", "control_id", "framework", "framework_version", "title", "description", "category", "severity", "requires", "max_evidence_age_hours", "rule", "citations", "remediation", "owner_role_hint"],
            "properties": {
                "id": { "type": "string" },
                "plugin_id": { "type": "string" },
                "control_id": { "type": "string" },
                "framework": { "type": "string" },
                "framework_version": { "type": "string" },
                "title": { "type": "string" },
                "description": { "type": "string" },
                "category": { "type": "string" },
                "severity": { "type": "string", "enum": ["critical", "high", "medium", "low"] },
                "requires": { "type": "array", "items": { "type": "string" } },
                "max_evidence_age_hours": { "type": "integer" },
                "rule": { "type": "object" },
                "manual_evidence": { "type": ["object", "null"] },
                "citations": { "type": "array", "items": { "type": "object" } },
                "remediation": { "type": "string" },
                "owner_role_hint": { "type": "string" },
                "evidence_guidance": { "anyOf": [{ "$ref": "#/components/schemas/ControlEvidenceGuidance" }, { "type": "null" }] }
            }
        },
        "MissingEvidence": {
            "type": "object",
            "required": ["evidence_type", "present", "route", "provider", "action", "required_fields"],
            "properties": {
                "evidence_type": { "type": "string" },
                "present": { "type": "boolean" },
                "route": { "type": "string", "enum": ["bundled_local_collector", "connector", "manual_upload", "connector_or_manual"] },
                "provider": { "type": "string" },
                "action": { "type": "string" },
                "required_fields": { "type": "array", "items": { "type": "string" } }
            }
        },
        "ControlEvidenceGuidance": {
            "type": "object",
            "required": ["control_id", "framework", "mode", "missing", "summary"],
            "properties": {
                "control_id": { "type": "string" },
                "framework": { "type": "string" },
                "mode": { "type": "string", "enum": ["manual", "automated"] },
                "missing": { "type": "array", "items": { "$ref": "#/components/schemas/MissingEvidence" } },
                "summary": { "type": "string" }
            }
        },
        "FirstEvidenceChecklist": {
            "type": "object",
            "required": ["framework", "total_controls", "manual_controls", "automated_controls", "steps", "enterprise_note"],
            "properties": {
                "framework": { "type": ["string", "null"] },
                "total_controls": { "type": "integer" },
                "manual_controls": { "type": "integer" },
                "automated_controls": { "type": "integer" },
                "steps": { "type": "array", "items": { "type": "object", "required": ["id", "title", "action", "route", "evidence_types", "controls_affected", "done"], "properties": {
                    "id": { "type": "string" },
                    "title": { "type": "string" },
                    "action": { "type": "string" },
                    "route": { "type": "string", "enum": ["bundled_local_collector", "connector", "manual_upload", "connector_or_manual"] },
                    "evidence_types": { "type": "array", "items": { "type": "string" } },
                    "controls_affected": { "type": "integer" },
                    "done": { "type": "boolean" }
                } } },
                "enterprise_note": { "type": "string" }
            }
        },
        "EvidenceRecord": {
            "type": "object",
            "required": ["id", "org_id", "entity_id", "schema_version", "source_plugin_id", "evidence_type", "resource_id", "resource_name", "collection_status", "raw", "normalized", "content_hash", "collected_at"],
            "properties": {
                "id": { "type": "string" },
                "org_id": { "type": "string" },
                "entity_id": { "type": "string" },
                "plugin_instance_id": { "type": ["string", "null"] },
                "schema_version": { "type": "string" },
                "source_plugin_id": { "type": "string" },
                "evidence_type": { "type": "string" },
                "resource_id": { "type": "string" },
                "resource_name": { "type": "string" },
                "collection_status": { "type": "string" },
                "collection_error": { "type": ["string", "null"] },
                "raw": { "type": "object" },
                "normalized": { "type": "object" },
                "content_hash": { "type": "string" },
                "supersedes_id": { "type": ["string", "null"] },
                "collected_at": { "type": "string" }
            }
        },
        "ManualEvidence": {
            "type": "object",
            "required": ["id", "control_id", "common_control_id", "title", "document_ref", "file_type", "summary", "attestation", "content_hash", "submitted_by", "created_at"],
            "properties": {
                "id": { "type": "string" },
                "control_id": { "type": "string" },
                "common_control_id": { "type": ["string", "null"] },
                "title": { "type": "string" },
                "document_ref": { "type": "string" },
                "file_type": { "type": "string" },
                "summary": { "type": "string" },
                "attestation": { "type": "string" },
                "content_hash": { "type": "string" },
                "submitted_by": { "type": "string" },
                "expires_at": { "type": ["string", "null"] },
                "storage_key": { "type": ["string", "null"] },
                "original_filename": { "type": ["string", "null"] },
                "mime_type": { "type": ["string", "null"] },
                "size_bytes": { "type": ["integer", "null"] },
                "created_at": { "type": "string" }
            }
        },
        "Finding": {
            "type": "object",
            "required": ["id", "org_id", "entity_id", "framework", "framework_version", "control_id", "control_title", "severity", "resource_id", "status", "reason", "remediation", "evidence_ids", "details", "triage_note", "first_seen", "last_seen"],
            "properties": {
                "id": { "type": "string" },
                "org_id": { "type": "string" },
                "entity_id": { "type": "string" },
                "framework": { "type": "string" },
                "framework_version": { "type": "string" },
                "control_id": { "type": "string" },
                "control_title": { "type": "string" },
                "severity": { "type": "string", "enum": ["critical", "high", "medium", "low"] },
                "resource_id": { "type": "string" },
                "status": { "type": "string", "enum": ["pass", "fail", "partial", "unknown"] },
                "reason": { "type": "string" },
                "remediation": { "type": "string" },
                "evidence_ids": { "type": "array", "items": { "type": "string" } },
                "details": { "type": "object" },
                "owner_user_id": { "type": ["string", "null"] },
                "triage_note": { "type": "string" },
                "first_seen": { "type": "string" },
                "last_seen": { "type": "string" }
            }
        },
        "FindingDetail": {
            "type": "object",
            "allOf": [
                { "$ref": "#/components/schemas/Finding" },
                {
                    "type": "object",
                    "required": ["history", "evidence", "citations"],
                    "properties": {
                        "history": { "type": "array", "items": { "type": "object" } },
                        "evidence": { "type": "array", "items": { "$ref": "#/components/schemas/EvidenceRecord" } },
                        "citations": { "type": "array", "items": { "type": "object" } }
                    }
                }
            ]
        }
    })
}

fn schemas_exports_jobs_ai() -> Value {
    json!({
        "ExportRecord": {
            "type": "object",
            "required": ["id", "scope", "format", "status", "created_by", "checksum", "row_count", "created_at", "expires_at"],
            "properties": {
                "id": { "type": "string" },
                "scope": { "type": "object" },
                "format": { "type": "string", "enum": ["csv", "json", "pdf"] },
                "status": { "type": "string" },
                "created_by": { "type": "string" },
                "checksum": { "type": "string" },
                "row_count": { "type": "integer" },
                "created_at": { "type": "string" },
                "expires_at": { "type": "string" }
            }
        },
        "JobRun": {
            "type": "object",
            "required": ["id", "job_type", "idempotency_key", "status", "attempts", "result_summary", "created_at"],
            "properties": {
                "id": { "type": "string" },
                "job_type": { "type": "string" },
                "target_id": { "type": ["string", "null"] },
                "idempotency_key": { "type": "string" },
                "status": { "type": "string" },
                "attempts": { "type": "integer" },
                "result_summary": { "type": "object" },
                "error_message": { "type": ["string", "null"] },
                "started_at": { "type": ["string", "null"] },
                "finished_at": { "type": ["string", "null"] },
                "created_at": { "type": "string" }
            }
        },
        "AIStatus": {
            "type": "object",
            "required": ["configured", "source", "provider", "model", "base_url", "has_api_key", "enabled", "assistive_only", "local_model_supported"],
            "properties": {
                "configured": { "type": "boolean" },
                "source": { "type": "string" },
                "provider": { "type": "string" },
                "model": { "type": "string" },
                "base_url": { "type": "string" },
                "has_api_key": { "type": "boolean" },
                "enabled": { "type": "boolean" },
                "assistive_only": { "type": "boolean" },
                "local_model_supported": { "type": "boolean" }
            }
        },
        "MappingSuggestionResponse": {
            "type": "object",
            "required": ["assistive_only", "requires_human_confirmation", "mode", "note", "suggestions", "retrieved_clauses", "pii_redacted_counts"],
            "properties": {
                "assistive_only": { "type": "boolean" },
                "requires_human_confirmation": { "type": "boolean" },
                "mode": { "type": "string" },
                "model": { "type": ["string", "null"] },
                "note": { "type": "string" },
                "suggestions": { "type": "array", "items": { "type": "object" } },
                "retrieved_clauses": { "type": "array", "items": { "type": "object" } },
                "pii_redacted_counts": { "type": "object", "additionalProperties": { "type": "integer" } }
            }
        },
        "ExplainFindingResponse": {
            "type": "object",
            "required": ["assistive_only", "mode", "provider", "explanation", "citations", "pii_redacted_counts"],
            "properties": {
                "assistive_only": { "type": "boolean" },
                "mode": { "type": "string" },
                "provider": { "type": "string" },
                "model": { "type": ["string", "null"] },
                "explanation": { "type": "string" },
                "citations": { "type": "array", "items": { "type": "object" } },
                "pii_redacted_counts": { "type": "object", "additionalProperties": { "type": "integer" } }
            }
        }
    })
}

fn paths_demo() -> Value {
    let session = json!({ "description": "Session inside the demo workspace", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/DemoSession" } } } });
    json!({
        "/v1/demo": {
            "get": {
                "summary": "Whether a demo workspace exists and what it was seeded with",
                "description": "The demo workspace is a separate workspace with its own database, filled with fictional sample data. Send `X-Sampati-Workspace: demo` together with the demo session cookie to call any other endpoint against it.",
                "responses": {
                    "200": { "description": "Demo status", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/DemoStatus" } } } },
                    "401": { "description": "Sign-in required once the instance is set up" }
                }
            },
            "delete": {
                "summary": "Delete the demo workspace and all of its data",
                "responses": {
                    "200": { "description": "Removed (or nothing to remove)" },
                    "403": { "description": "Editor role required" },
                    "404": { "description": "Demo mode disabled" },
                    "409": { "description": "SAMPATI_DEMO_DIR overlaps the primary workspace" },
                    "429": { "description": "Too many start, reset and remove calls" }
                }
            }
        },
        "/v1/demo/start": {
            "post": {
                "summary": "Enter the demo workspace, seeding it first if it does not exist",
                "responses": {
                    "200": session,
                    "403": { "description": "Editor role required to create the workspace" },
                    "404": { "description": "Demo mode disabled" },
                    "409": { "description": "No YAML compliance pack installed to build sample data from, or SAMPATI_DEMO_DIR overlaps the primary workspace" },
                    "429": { "description": "Too many start, reset and remove calls" }
                }
            }
        },
        "/v1/demo/reset": {
            "post": {
                "summary": "Discard the demo workspace and seed a fresh one",
                "responses": {
                    "200": session,
                    "403": { "description": "Editor role required" },
                    "404": { "description": "Demo mode disabled" },
                    "409": { "description": "SAMPATI_DEMO_DIR overlaps the primary workspace" },
                    "429": { "description": "Too many start, reset and remove calls" }
                }
            }
        }
    })
}

fn schemas_demo() -> Value {
    json!({
        "DemoSeedSummary": {
            "type": "object",
            "required": ["seeded_at", "packs", "controls", "evidence_records", "manual_uploads", "findings_pass", "findings_fail", "findings_partial", "findings_unknown"],
            "properties": {
                "seeded_at": { "type": "string" },
                "packs": { "type": "integer" },
                "controls": { "type": "integer" },
                "evidence_records": { "type": "integer" },
                "manual_uploads": { "type": "integer" },
                "findings_pass": { "type": "integer" },
                "findings_fail": { "type": "integer" },
                "findings_partial": { "type": "integer" },
                "findings_unknown": { "type": "integer" }
            }
        },
        "DemoStatus": {
            "type": "object",
            "required": ["enabled", "active"],
            "properties": {
                "enabled": { "type": "boolean" },
                "active": { "type": "boolean" },
                "summary": { "oneOf": [{ "$ref": "#/components/schemas/DemoSeedSummary" }, { "type": "null" }] }
            }
        },
        "DemoSession": {
            "type": "object",
            "description": "The demo session token travels only in its HttpOnly cookie (Set-Cookie), never in this body.",
            "required": ["user", "summary"],
            "properties": {
                "user": { "$ref": "#/components/schemas/User" },
                "summary": { "$ref": "#/components/schemas/DemoSeedSummary" }
            }
        }
    })
}

fn integration_spec() -> Value {
    serde_json::from_str(include_str!("integration_openapi.json"))
        .expect("checked integration OpenAPI fragment")
}

pub fn generate_openapi_spec() -> Value {
    let mut paths = Map::new();
    insert_all(&mut paths, paths_health_and_auth());
    insert_all(&mut paths, paths_overview_and_plugins());
    insert_all(&mut paths, paths_evidence_findings_ai());
    insert_all(&mut paths, paths_demo());
    let integration = integration_spec();
    insert_all(&mut paths, integration["paths"].clone());

    let mut schemas = Map::new();
    insert_all(&mut schemas, schemas_identity_and_posture());
    insert_all(&mut schemas, schemas_common_controls());
    insert_all(&mut schemas, schemas_plugins_and_findings());
    insert_all(&mut schemas, schemas_exports_jobs_ai());
    insert_all(&mut schemas, schemas_demo());
    insert_all(&mut schemas, integration["components"]["schemas"].clone());

    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Sampati Community Edition API",
            "version": "0.1.2",
            "description": "Local-first compliance automation engine API implemented in Rust (Axum + embedded SQLite + isolated JS/Rust subprocess plugins).",
            "license": {
                "name": "GNU AGPL-3.0-or-later"
            }
        },
        "paths": Value::Object(paths),
        "components": {
            "schemas": Value::Object(schemas),
            "securitySchemes": integration["components"]["securitySchemes"].clone(),
            "responses": integration["components"]["responses"].clone()
        }
    })
}
