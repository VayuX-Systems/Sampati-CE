use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use rusqlite::params;
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use sampati_core::core::posture::{load_posture_history, record_posture_snapshot};
use sampati_core::db::{Database, TenantScope};
use serde_json::{Value, json};
use tower::ServiceExt;

fn at(y: i32, m: u32, d: u32, h: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap()
}

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn seed_tenant(db: &Database, org: &str, entity: &str) -> TenantScope {
    let conn = db.lock();
    let now = "2026-01-01T00:00:00+00:00";
    conn.execute(
        "INSERT INTO organizations (id, name, slug, created_at, updated_at) VALUES (?1, ?2, ?1, ?3, ?3)",
        params![org, format!("Org {org}"), now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO entities (id, org_id, name, slug, created_at, updated_at) VALUES (?1, ?2, ?3, ?1, ?4, ?4)",
        params![entity, org, format!("Entity {entity}"), now],
    )
    .unwrap();
    TenantScope {
        org_id: org.to_string(),
        entity_id: entity.to_string(),
    }
}

fn add_control(db: &Database, framework: &str, version: &str, control_id: &str) {
    let conn = db.lock();
    conn.execute(
        "INSERT INTO controls (id, plugin_id, control_id, framework, framework_version, title, description, remediation, created_at, updated_at)
         VALUES (?1, 'test.pack', ?2, ?3, ?4, 'title', 'description', 'fix it', ?5, ?5)",
        params![
            format!("{framework}-{version}-{control_id}"),
            control_id,
            framework,
            version,
            "2026-01-01T00:00:00+00:00"
        ],
    )
    .unwrap();
}

fn set_finding(
    db: &Database,
    scope: &TenantScope,
    framework: &str,
    control_id: &str,
    status: &str,
) {
    let conn = db.lock();
    conn.execute(
        "INSERT INTO findings (id, org_id, entity_id, framework, framework_version, control_id, control_title, severity, resource_id, status, reason, remediation, first_seen, last_seen, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, '1', ?5, 'title', 'high', 'res-1', ?6, 'reason', 'fix it', ?7, ?7, ?7, ?7)
         ON CONFLICT(org_id, entity_id, framework, control_id, resource_id) DO UPDATE SET status = excluded.status",
        params![
            format!("{}-{framework}-{control_id}", scope.entity_id),
            &scope.org_id,
            &scope.entity_id,
            framework,
            control_id,
            status,
            "2026-01-01T00:00:00+00:00"
        ],
    )
    .unwrap();
}

#[test]
fn snapshot_is_stored_per_framework_and_unknown_is_never_counted_as_pass() {
    let db = Database::open_in_memory().unwrap();
    let scope = seed_tenant(&db, "org-1", "ent-1");
    for id in ["A-1", "A-2", "A-3", "A-4"] {
        add_control(&db, "ALPHA", "1", id);
    }
    add_control(&db, "BETA", "1", "B-1");
    add_control(&db, "BETA", "1", "B-2");
    set_finding(&db, &scope, "ALPHA", "A-1", "pass");
    set_finding(&db, &scope, "ALPHA", "A-2", "fail");
    set_finding(&db, &scope, "ALPHA", "A-3", "partial");
    // A-4 and both BETA controls have no finding at all.

    let written = {
        let conn = db.lock();
        record_posture_snapshot(&conn, &scope, at(2026, 3, 10, 9)).unwrap()
    };
    assert_eq!(written, 2);

    let conn = db.lock();
    let history =
        load_posture_history(&conn, &scope, day(2026, 3, 1), day(2026, 3, 31), None).unwrap();
    assert_eq!(history.frameworks, vec!["ALPHA", "BETA"]);
    assert_eq!(history.points.len(), 2);

    let alpha = &history.points[0];
    assert_eq!(alpha.date, "2026-03-10");
    assert_eq!(
        (
            alpha.control_count,
            alpha.pass_count,
            alpha.fail_count,
            alpha.partial_count,
            alpha.unknown_count
        ),
        (4, 1, 1, 1, 1)
    );
    assert_eq!(alpha.posture_score, 25.0);

    let beta = &history.points[1];
    assert_eq!((beta.pass_count, beta.unknown_count), (0, 2));
    assert_eq!(beta.posture_score, 0.0);

    assert_eq!(history.overall.len(), 1);
    assert_eq!(history.overall[0].control_count, 6);
    assert_eq!(history.overall[0].pass_count, 1);
    assert_eq!(history.overall[0].posture_score, 16.7);
}

#[test]
fn same_day_snapshot_is_replaced_and_new_day_adds_a_point() {
    let db = Database::open_in_memory().unwrap();
    let scope = seed_tenant(&db, "org-1", "ent-1");
    add_control(&db, "ALPHA", "1", "A-1");
    add_control(&db, "ALPHA", "1", "A-2");

    {
        let conn = db.lock();
        record_posture_snapshot(&conn, &scope, at(2026, 3, 10, 8)).unwrap();
    }
    set_finding(&db, &scope, "ALPHA", "A-1", "pass");
    {
        let conn = db.lock();
        record_posture_snapshot(&conn, &scope, at(2026, 3, 10, 20)).unwrap();
    }
    set_finding(&db, &scope, "ALPHA", "A-2", "pass");
    {
        let conn = db.lock();
        record_posture_snapshot(&conn, &scope, at(2026, 3, 12, 1)).unwrap();
    }

    let conn = db.lock();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM posture_snapshots", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 2, "one row per framework per day");

    let history =
        load_posture_history(&conn, &scope, day(2026, 3, 1), day(2026, 3, 31), None).unwrap();
    let scores: Vec<(&str, f64)> = history
        .points
        .iter()
        .map(|p| (p.date.as_str(), p.posture_score))
        .collect();
    assert_eq!(scores, vec![("2026-03-10", 50.0), ("2026-03-12", 100.0)]);
}

#[test]
fn date_range_is_inclusive_and_framework_filter_narrows_points_and_overall() {
    let db = Database::open_in_memory().unwrap();
    let scope = seed_tenant(&db, "org-1", "ent-1");
    add_control(&db, "ALPHA", "1", "A-1");
    add_control(&db, "BETA", "1", "B-1");
    set_finding(&db, &scope, "ALPHA", "A-1", "pass");
    {
        let conn = db.lock();
        for d in [1, 5, 9] {
            record_posture_snapshot(&conn, &scope, at(2026, 4, d, 12)).unwrap();
        }
    }

    let conn = db.lock();
    let window =
        load_posture_history(&conn, &scope, day(2026, 4, 5), day(2026, 4, 9), None).unwrap();
    let dates: Vec<&str> = window.overall.iter().map(|p| p.date.as_str()).collect();
    assert_eq!(dates, vec!["2026-04-05", "2026-04-09"]);
    assert_eq!(window.points.len(), 4);
    assert_eq!(window.overall[0].posture_score, 50.0);

    let alpha_only = load_posture_history(
        &conn,
        &scope,
        day(2026, 4, 1),
        day(2026, 4, 30),
        Some("ALPHA"),
    )
    .unwrap();
    assert_eq!(alpha_only.frameworks, vec!["ALPHA"]);
    assert_eq!(alpha_only.points.len(), 3);
    assert!(alpha_only.overall.iter().all(|p| p.posture_score == 100.0));

    let empty =
        load_posture_history(&conn, &scope, day(2025, 1, 1), day(2025, 1, 31), None).unwrap();
    assert!(empty.points.is_empty() && empty.overall.is_empty() && empty.frameworks.is_empty());
}

#[test]
fn history_is_isolated_per_tenant_and_drops_frameworks_removed_the_same_day() {
    let db = Database::open_in_memory().unwrap();
    let one = seed_tenant(&db, "org-1", "ent-1");
    let two = seed_tenant(&db, "org-2", "ent-2");
    add_control(&db, "ALPHA", "1", "A-1");
    add_control(&db, "BETA", "1", "B-1");
    set_finding(&db, &one, "ALPHA", "A-1", "pass");
    {
        let conn = db.lock();
        record_posture_snapshot(&conn, &one, at(2026, 5, 2, 6)).unwrap();
        record_posture_snapshot(&conn, &two, at(2026, 5, 2, 6)).unwrap();
    }

    {
        let conn = db.lock();
        let h1 =
            load_posture_history(&conn, &one, day(2026, 5, 1), day(2026, 5, 31), None).unwrap();
        let h2 =
            load_posture_history(&conn, &two, day(2026, 5, 1), day(2026, 5, 31), None).unwrap();
        assert_eq!(h1.overall[0].pass_count, 1);
        assert_eq!(
            h2.overall[0].pass_count, 0,
            "tenant two must not see tenant one's pass"
        );
    }

    // The BETA pack is uninstalled later the same day.
    {
        let conn = db.lock();
        conn.execute("DELETE FROM controls WHERE framework = 'BETA'", [])
            .unwrap();
        record_posture_snapshot(&conn, &one, at(2026, 5, 2, 18)).unwrap();
        let h1 =
            load_posture_history(&conn, &one, day(2026, 5, 1), day(2026, 5, 31), None).unwrap();
        assert_eq!(h1.frameworks, vec!["ALPHA"]);
        let h2 =
            load_posture_history(&conn, &two, day(2026, 5, 1), day(2026, 5, 31), None).unwrap();
        assert_eq!(
            h2.frameworks,
            vec!["ALPHA", "BETA"],
            "other tenant's rows are untouched"
        );
    }
}

/// Session tokens are returned only in the HttpOnly cookie, never in
/// the response body. Like a real client, tests read the token from
/// Set-Cookie; it is surfaced as `access_token` purely so test call
/// sites can use it as a bearer token.
fn cookie_session_token(headers: &axum::http::HeaderMap) -> Option<String> {
    for cookie in headers.get_all(axum::http::header::SET_COOKIE) {
        let Ok(cookie) = cookie.to_str() else {
            continue;
        };
        let Some((name, rest)) = cookie.split_once('=') else {
            continue;
        };
        if name == "sampati_session" || name == "sampati_demo_session" {
            let token = rest.split(';').next().unwrap_or_default();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    None
}

async fn body_json(resp: axum::response::Response) -> Value {
    let cookie_token = cookie_session_token(resp.headers());
    let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let mut value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if let (Some(token), Some(obj)) = (cookie_token, value.as_object_mut()) {
        obj.entry("access_token".to_string())
            .or_insert(Value::String(token));
    }
    value
}

#[tokio::test]
async fn history_endpoint_requires_auth_validates_dates_and_reflects_evaluation() {
    let temp = tempfile::tempdir().unwrap();
    let plugins_dir = temp.path().join("plugins");
    let pack = plugins_dir.join("unit.trend");
    std::fs::create_dir_all(pack.join("controls")).unwrap();
    std::fs::write(
        pack.join("manifest.yaml"),
        r#"schema_version: "1.0.0"
id: "unit.trend"
name: "Unit Trend Pack"
version: "0.1.0"
plugin_type: "compliance"
sdk_version: ">=0.1.0,<0.2.0"
runtime: "yaml"
entrypoint: "controls"
description: "Declarative pack used to exercise posture history."
framework: "UNIT-TREND"
framework_version: "1"
requires_evidence_types:
  - "unit.policy"
"#,
    )
    .unwrap();
    std::fs::write(
        pack.join("controls").join("controls.yaml"),
        r#"controls:
- schema_version: 1.0.0
  control_id: TREND-01
  framework: UNIT-TREND
  framework_version: "1"
  title: A policy document is on file
  description: Manual control with no evidence uploaded.
  category: governance
  severity: medium
  owner_role_hint: admin
  requires:
  - unit.policy
  max_evidence_age_hours: 720
  rule:
    engine: manual
  manual_evidence:
    guidance: Upload the policy.
    accepted_types:
    - pdf
    review_interval_days: 180
  citations:
  - source: Unit Trend Standard
    clause: "1.1"
  remediation: Write and upload the policy.
"#,
    )
    .unwrap();

    let mut settings = Settings::for_test(temp.path());
    settings.plugins_dir = plugins_dir;
    let state = AppState::initialize(settings, None).unwrap();
    let app = build_router(state);

    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/posture/history")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let boot = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/bootstrap")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "org_name": "Trend Org",
                        "entity_name": "Trend Entity",
                        "industry": "SaaS",
                        "admin_email": "admin@example.com",
                        "admin_name": "Trend Admin",
                        "admin_password": "StrongAdminPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(boot.status(), StatusCode::CREATED);
    let token = body_json(boot).await["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let get = |uri: &str| {
        Request::builder()
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap()
    };

    // Nothing has been evaluated yet, so there is no history.
    let before = app
        .clone()
        .oneshot(get("/v1/posture/history"))
        .await
        .unwrap();
    assert_eq!(before.status(), StatusCode::OK);
    let before = body_json(before).await;
    assert_eq!(before["points"].as_array().unwrap().len(), 0);

    for bad in [
        "/v1/posture/history?from=10-03-2026",
        "/v1/posture/history?from=2026-03-10&to=2026-03-01",
        "/v1/posture/history?from=2024-01-01&to=2026-03-01",
    ] {
        let resp = app.clone().oneshot(get(bad)).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{bad}");
    }

    let eval = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/findings/evaluate")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(eval.status(), StatusCode::OK);

    let after = app
        .clone()
        .oneshot(get("/v1/posture/history"))
        .await
        .unwrap();
    assert_eq!(after.status(), StatusCode::OK);
    let after = body_json(after).await;
    let today = Utc::now().date_naive().format("%Y-%m-%d").to_string();
    assert_eq!(after["to"], today);
    assert_eq!(after["frameworks"], json!(["UNIT-TREND"]));
    let point = &after["points"][0];
    assert_eq!(point["date"], today);
    assert_eq!(point["control_count"], 1);
    assert_eq!(point["unknown_count"], 1, "no evidence must stay unknown");
    assert_eq!(point["pass_count"], 0);
    assert_eq!(after["overall"][0]["posture_score"], 0.0);

    let other = app
        .clone()
        .oneshot(get("/v1/posture/history?framework=SOMETHING-ELSE"))
        .await
        .unwrap();
    assert_eq!(
        body_json(other).await["points"].as_array().unwrap().len(),
        0
    );
}
