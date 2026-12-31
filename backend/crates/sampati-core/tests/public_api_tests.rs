use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use serde_json::{Value, json};
use tower::ServiceExt;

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

async fn json_body(response: axum::response::Response) -> Value {
    let cookie_token = cookie_session_token(response.headers());
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let mut value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if let (Some(token), Some(obj)) = (cookie_token, value.as_object_mut()) {
        obj.entry("access_token".to_string())
            .or_insert(Value::String(token));
    }
    value
}

#[tokio::test]
async fn machine_key_is_scoped_and_revocable_over_http() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::initialize(Settings::for_test(dir.path()), None).unwrap();
    let router = build_router(state.clone());

    let boot = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/auth/bootstrap")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"org_name":"Example","entity_name":"Default",
            "industry":"Technology","admin_email":"admin@example.test","admin_name":"Admin",
            "admin_password":"StrongAdminPassword123!"})
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(boot.status(), StatusCode::CREATED);
    let token = json_body(boot).await["access_token"]
        .as_str()
        .unwrap()
        .to_string();

    let created = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/api-keys")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::from(
                    json!({"name":"read findings","scopes":["findings:read"]}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let created = json_body(created).await;
    let key = created["key"].as_str().unwrap();
    let id = created["id"].as_str().unwrap();
    assert!(!key.is_empty());

    {
        let conn = state.db.lock();
        let org: String = conn
            .query_row("SELECT id FROM organizations LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let now = sampati_core::db::now_iso();
        conn.execute("INSERT INTO entities (id,org_id,name,slug,created_at,updated_at) VALUES ('other',?1,'Other','other',?2,?2)", rusqlite::params![&org,&now]).unwrap();
        conn.execute("INSERT INTO findings (id,org_id,entity_id,framework,framework_version,control_id,control_title,severity,resource_id,reason,remediation,first_seen,last_seen,created_at,updated_at) VALUES ('other-finding',?1,'other','FW','1','C','Control','high','r','reason','fix',?2,?2,?2,?2)", rusqlite::params![&org,&now]).unwrap();
    }

    let findings = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/public/findings")
                .header("x-sampati-api-key", key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(findings.status(), StatusCode::OK);
    assert_eq!(json_body(findings).await, json!([]));
    let mut rotated = state.clone();
    rotated.settings.jwt_secret = "rotated-session-signing-secret-for-test".to_string();
    let jwt_rotated_router = build_router(rotated);
    let still_authorized = jwt_rotated_router
        .oneshot(
            Request::builder()
                .uri("/v1/public/findings")
                .header("x-sampati-api-key", key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(still_authorized.status(), StatusCode::OK);
    let wrong = format!(
        "{}{}",
        &key[..key.len() - 1],
        if key.ends_with('x') { "y" } else { "x" }
    );
    let invalid = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/public/findings")
                .header("x-sampati-api-key", wrong)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::UNAUTHORIZED);
    let controls = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/public/controls")
                .header("x-sampati-api-key", key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(controls.status(), StatusCode::FORBIDDEN);
    let users = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/users")
                .header("x-sampati-api-key", key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(users.status(), StatusCode::UNAUTHORIZED);

    {
        let conn = state.db.lock();
        conn.execute(
            "UPDATE api_keys SET expires_at = '2000-01-01T00:00:00+00:00' WHERE id = ?1",
            rusqlite::params![id],
        )
        .unwrap();
    }
    let expired = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/public/findings")
                .header("x-sampati-api-key", key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(expired.status(), StatusCode::UNAUTHORIZED);
    {
        let conn = state.db.lock();
        conn.execute(
            "UPDATE api_keys SET expires_at = NULL WHERE id = ?1",
            rusqlite::params![id],
        )
        .unwrap();
    }

    let revoked = router
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/v1/api-keys/{id}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::NO_CONTENT);
    let denied = router
        .oneshot(
            Request::builder()
                .uri("/v1/public/findings")
                .header("x-sampati-api-key", key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

    let conn = state.db.lock();
    let actions: i64 = conn.query_row("SELECT count(*) FROM audit_events WHERE action IN ('api_key.create','api_key.use','api_key.revoke')", [], |r| r.get(0)).unwrap();
    assert_eq!(actions, 4);
}

#[test]
fn migration_from_existing_v1_preserves_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(include_str!("../src/db/schema.sql"))
            .unwrap();
        conn.execute("INSERT INTO organizations (id,name,slug,created_at,updated_at) VALUES ('old','Old','old','t','t')", []).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
    }
    let db = sampati_core::db::Database::open(&path).unwrap();
    let conn = db.lock();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, sampati_core::db::Database::CURRENT_SCHEMA_VERSION);
    let old: String = conn
        .query_row("SELECT name FROM organizations WHERE id='old'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(old, "Old");
    let keys: i64 = conn
        .query_row("SELECT count(*) FROM api_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(keys, 0);
}

#[test]
fn event_and_delivery_roll_back_with_domain_write() {
    use rusqlite::params;
    let db = sampati_core::db::Database::open_in_memory().unwrap();
    let conn = db.lock();
    let now = sampati_core::db::now_iso();
    conn.execute("INSERT INTO organizations (id,name,slug,created_at,updated_at) VALUES ('o','Org','o',?1,?1)", params![&now]).unwrap();
    conn.execute("INSERT INTO entities (id,org_id,name,slug,created_at,updated_at) VALUES ('e','o','Entity','e',?1,?1)", params![&now]).unwrap();
    conn.execute("INSERT INTO encrypted_secrets (id,org_id,entity_id,key_version,ciphertext,rotated_at,created_at,updated_at) VALUES ('s','o','e','v1','encrypted',?1,?1,?1)", params![&now]).unwrap();
    conn.execute("INSERT INTO webhook_subscriptions (id,org_id,entity_id,destination_url,secret_id,events_json,created_at) VALUES ('w','o','e','https://example.test/hook','s','[\"evidence.collected\",\"finding.created\"]',?1)", params![&now]).unwrap();
    conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    conn.execute("INSERT INTO evidence (id,org_id,entity_id,source_plugin_id,evidence_type,resource_id,resource_name,content_hash,collected_at,created_at) VALUES ('ev','o','e','p','kind','resource','Resource','hash',?1,?1)", params![&now]).unwrap();
    let queued: i64 = conn
        .query_row("SELECT count(*) FROM webhook_deliveries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(queued, 1);
    conn.execute_batch("ROLLBACK").unwrap();
    let queued: i64 = conn
        .query_row("SELECT count(*) FROM webhook_deliveries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(queued, 0);
    let evidence: i64 = conn
        .query_row("SELECT count(*) FROM evidence", [], |r| r.get(0))
        .unwrap();
    assert_eq!(evidence, 0);
}

#[test]
fn finding_creation_and_posture_count_changes_are_distinct_events() {
    let db = sampati_core::db::Database::open_in_memory().unwrap();
    let conn = db.lock();
    let now = sampati_core::db::now_iso();
    conn.execute("INSERT INTO organizations (id,name,slug,created_at,updated_at) VALUES ('o','Org','o',?1,?1)", rusqlite::params![&now]).unwrap();
    conn.execute("INSERT INTO entities (id,org_id,name,slug,created_at,updated_at) VALUES ('e','o','Entity','e',?1,?1)", rusqlite::params![&now]).unwrap();
    conn.execute("INSERT INTO findings (id,org_id,entity_id,framework,framework_version,control_id,control_title,severity,resource_id,reason,remediation,first_seen,last_seen,created_at,updated_at) VALUES ('f','o','e','FW','1','C','Control','high','r','reason','fix',?1,?1,?1,?1)", rusqlite::params![&now]).unwrap();
    conn.execute("UPDATE findings SET status = 'pass' WHERE id = 'f'", [])
        .unwrap();
    let creations: i64 = conn
        .query_row(
            "SELECT count(*) FROM webhook_events WHERE event_type = 'finding.created'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(creations, 1);
    conn.execute("INSERT INTO posture_snapshots (id,org_id,entity_id,snapshot_date,framework,framework_version,control_count,pass_count,unknown_count,posture_score,recorded_at) VALUES ('p1','o','e','2026-12-29','FW','1',1000,499,501,49.9,?1)", rusqlite::params![&now]).unwrap();
    conn.execute("INSERT INTO posture_snapshots (id,org_id,entity_id,snapshot_date,framework,framework_version,control_count,pass_count,unknown_count,posture_score,recorded_at) VALUES ('p2','o','e','2026-12-30','FW','1',1000,499,501,49.9,?1)", rusqlite::params![&now]).unwrap();
    let unchanged: i64 = conn
        .query_row(
            "SELECT count(*) FROM webhook_events WHERE event_type = 'posture.changed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(unchanged, 1);
    conn.execute(
        "UPDATE posture_snapshots SET fail_count = 1, unknown_count = 500 WHERE id = 'p2'",
        [],
    )
    .unwrap();
    let changed: i64 = conn
        .query_row(
            "SELECT count(*) FROM webhook_events WHERE event_type = 'posture.changed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(changed, 2);
}

#[tokio::test]
async fn router_domain_event_reaches_independently_verifying_receiver() {
    use axum::{Router, extract::State, http::HeaderMap, routing::post};
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    use tokio::sync::mpsc;

    unsafe { std::env::set_var("SAMPATI_WEBHOOK_ALLOW_LOCAL_HTTP", "true") };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (sender, mut received) = mpsc::channel::<(HeaderMap, Vec<u8>)>(1);
    async fn receive(
        State(sender): State<mpsc::Sender<(HeaderMap, Vec<u8>)>>,
        headers: HeaderMap,
        body: axum::body::Bytes,
    ) -> StatusCode {
        sender.send((headers, body.to_vec())).await.unwrap();
        StatusCode::NO_CONTENT
    }
    let receiver = tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new()
                .route("/hook", post(receive))
                .with_state(sender),
        )
        .await
        .unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    let state = AppState::initialize(Settings::for_test(dir.path()), None).unwrap();
    let router = build_router(state.clone());
    let boot = router.clone().oneshot(Request::builder().method("POST")
        .uri("/v1/auth/bootstrap").header(header::CONTENT_TYPE,"application/json")
        .body(Body::from(json!({"org_name":"Example","entity_name":"Default", "industry":"Technology",
            "admin_email":"admin@example.test","admin_name":"Admin","admin_password":"StrongAdminPassword123!"}).to_string())).unwrap()).await.unwrap();
    assert_eq!(boot.status(), StatusCode::CREATED);
    let token = json_body(boot).await["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let hook = router.clone().oneshot(Request::builder().method("POST").uri("/v1/webhooks")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE,"application/json")
        .body(Body::from(json!({"destination_url":format!("http://{address}/hook"),"events":["evidence.collected"]}).to_string())).unwrap()).await.unwrap();
    assert_eq!(hook.status(), StatusCode::CREATED);
    let secret = json_body(hook).await["signing_secret"]
        .as_str()
        .unwrap()
        .to_string();
    {
        let conn = state.db.lock();
        let (org, entity): (String, String) = conn
            .query_row("SELECT org_id,id FROM entities LIMIT 1", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        let now = sampati_core::db::now_iso();
        conn.execute("INSERT INTO evidence (id,org_id,entity_id,source_plugin_id,evidence_type,resource_id,resource_name,content_hash,collected_at,created_at) VALUES ('observed',?1,?2,'test','kind','r','Resource','hash',?3,?3)", rusqlite::params![org,entity,now]).unwrap();
    }
    let worker =
        sampati_core::core::webhooks::spawn_worker(state.db.clone(), state.keyring.clone());
    let (headers, raw) = tokio::time::timeout(std::time::Duration::from_secs(15), received.recv())
        .await
        .unwrap()
        .unwrap();
    let event_id = headers["x-sampati-event-id"].to_str().unwrap();
    let timestamp = headers["x-sampati-timestamp"]
        .to_str()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    let signature = headers["x-sampati-signature"]
        .to_str()
        .unwrap()
        .strip_prefix("v1=")
        .unwrap();
    let mut verifier = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    verifier.update(format!("v1.{timestamp}.{event_id}.").as_bytes());
    verifier.update(&raw);
    verifier
        .verify_slice(&hex::decode(signature).unwrap())
        .unwrap();
    let payload: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(payload["id"], event_id);
    assert_eq!(payload["type"], "evidence.collected");
    assert_eq!(payload["data"]["evidence_id"], "observed");
    assert!(payload["data"].get("raw").is_none());
    worker.abort();
    receiver.abort();
    unsafe { std::env::remove_var("SAMPATI_WEBHOOK_ALLOW_LOCAL_HTTP") };
}
