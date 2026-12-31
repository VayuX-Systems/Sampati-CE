// SPDX-License-Identifier: AGPL-3.0-or-later
//! Dashboard list pagination: filters/search/sort run server-side before
//! the limit, totals travel in headers, older evidence stays reachable,
//! and list GETs compress + revalidate with an ETag.

use std::io::Read;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use flate2::read::GzDecoder;
use sampati_core::api::{AppState, build_router};
use sampati_core::config::Settings;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn body_bytes(response: axum::response::Response) -> Vec<u8> {
    to_bytes(response.into_body(), 32 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec()
}

async fn get(
    router: &axum::Router,
    uri: &str,
    token: &str,
    extra: &[(&str, &str)],
) -> axum::response::Response {
    let mut builder = Request::builder()
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    for (name, value) in extra {
        builder = builder.header(*name, *value);
    }
    router
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn get_json(router: &axum::Router, uri: &str, token: &str) -> (axum::http::HeaderMap, Value) {
    let response = get(router, uri, token, &[]).await;
    assert_eq!(response.status(), StatusCode::OK, "GET {uri}");
    let headers = response.headers().clone();
    let value: Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
    (headers, value)
}

fn header_usize(headers: &axum::http::HeaderMap, name: &str) -> usize {
    headers
        .get(name)
        .unwrap_or_else(|| panic!("missing header {name}"))
        .to_str()
        .unwrap()
        .parse()
        .unwrap()
}

#[tokio::test]
async fn dashboard_lists_paginate_filter_and_revalidate() {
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
    // The session token arrives only in the HttpOnly cookie.
    let token = boot
        .headers()
        .get(axum::http::header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|c| c.split_once('='))
        .map(|(_, rest)| rest.split(';').next().unwrap_or_default().to_string())
        .expect("session cookie");
    let _boot_body: Value = serde_json::from_slice(&body_bytes(boot).await).unwrap();

    // Seed well past one page of each list. Matching rows for the filter
    // tests sit beyond the first page / beyond the old evidence cap.
    {
        let conn = state.db.lock();
        let (org, entity): (String, String) = conn
            .query_row(
                "SELECT org_id, default_entity_id FROM users LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let now = sampati_core::db::now_iso();
        for i in 0..120 {
            let severity = ["critical", "high", "medium", "low"][i % 4];
            let status = if i % 3 == 0 { "fail" } else { "pass" };
            let framework = if i % 2 == 0 { "FW-A" } else { "FW-B" };
            let title = if i >= 110 {
                format!("Needle control {i}")
            } else {
                format!("Control {i}")
            };
            conn.execute(
                "INSERT INTO findings (id,org_id,entity_id,framework,framework_version,control_id,control_title,severity,resource_id,status,reason,remediation,first_seen,last_seen,created_at,updated_at)
                 VALUES (?1,?2,?3,?4,'1',?5,?6,?7,?8,?9,'reason','fix',?10,?10,?10,?10)",
                rusqlite::params![
                    format!("finding-{i}"),
                    &org,
                    &entity,
                    framework,
                    format!("C-{i:03}"),
                    title,
                    severity,
                    format!("resource-{i}"),
                    status,
                    &now
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO controls (id,plugin_id,control_id,framework,framework_version,title,description,category,severity,requires,remediation,created_at,updated_at)
                 VALUES (?1,'test.pack',?2,?3,'1',?4,?5,'general',?6,?7,'fix it',?8,?8)",
                rusqlite::params![
                    format!("control-{i}"),
                    format!("C-{i:03}"),
                    framework,
                    format!("Control title {i} {}", "with a reasonably long description ".repeat(4)),
                    format!("Description {i} {}", "detail ".repeat(30)),
                    severity,
                    if i % 2 == 0 { "[\"shared_evidence\"]" } else { "[\"other_evidence\"]" },
                    &now
                ],
            )
            .unwrap();
        }
        // 250 evidence rows: the newest 200 are type A, the oldest 50 are
        // type B. The old endpoint fetched the newest 200 then filtered,
        // so type B was unreachable.
        for i in 0..250 {
            let evidence_type = if i < 50 { "type.b" } else { "type.a" };
            let collected = format!("2026-01-{:02}T00:00:{:02}Z", (i / 60) + 1, i % 60);
            conn.execute(
                "INSERT INTO evidence (id,org_id,entity_id,schema_version,source_plugin_id,evidence_type,resource_id,resource_name,collection_status,raw,normalized,content_hash,collected_at,created_at)
                 VALUES (?1,?2,?3,'1','test.platform',?4,?5,?6,'complete','{}','{}',?7,?8,?8)",
                rusqlite::params![
                    format!("evidence-{i}"),
                    &org,
                    &entity,
                    evidence_type,
                    format!("resource-{i}"),
                    format!("Resource {i}"),
                    format!("hash-{i}"),
                    collected
                ],
            )
            .unwrap();
        }
        for i in 0..75 {
            conn.execute(
                "INSERT INTO manual_evidence_uploads (id,org_id,entity_id,control_id,title,document_ref,file_type,summary,content_hash,submitted_by,created_at)
                 VALUES (?1,?2,?3,'C-001',?4,'doc.pdf','pdf','summary',?5,'admin@example.test',?6)",
                rusqlite::params![
                    format!("manual-{i}"),
                    &org,
                    &entity,
                    format!("Manual {i}"),
                    format!("mhash-{i}"),
                    &now
                ],
            )
            .unwrap();
        }
    }

    // Findings: default page, totals, distinct pages.
    let (headers, page1) = get_json(&router, "/v1/findings", &token).await;
    assert_eq!(header_usize(&headers, "x-total-count"), 120);
    assert_eq!(header_usize(&headers, "x-limit"), 50);
    assert_eq!(header_usize(&headers, "x-total-pages"), 3);
    assert_eq!(page1.as_array().unwrap().len(), 50);
    // Severity sort: critical first.
    assert_eq!(page1[0]["severity"], "critical");

    let (_, page3) = get_json(&router, "/v1/findings?page=3&per_page=50", &token).await;
    assert_eq!(page3.as_array().unwrap().len(), 20);
    let page1_ids: Vec<&str> = page1
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert!(
        page3
            .as_array()
            .unwrap()
            .iter()
            .all(|f| !page1_ids.contains(&f["id"].as_str().unwrap())),
        "pages must not overlap"
    );

    // Filters and search see the whole dataset, not the first page.
    let (headers, fails) = get_json(&router, "/v1/findings?status=fail&limit=5", &token).await;
    assert_eq!(header_usize(&headers, "x-total-count"), 40);
    assert_eq!(fails.as_array().unwrap().len(), 5);
    let (headers, needle) = get_json(&router, "/v1/findings?search=needle", &token).await;
    assert_eq!(header_usize(&headers, "x-total-count"), 10);
    assert_eq!(needle.as_array().unwrap().len(), 10);

    // Invalid sort is a 400, not a silent fallback.
    let bad = get(&router, "/v1/findings?sort=drop_table", &token, &[]).await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    // Controls: paging, search, requirement filter, summary aggregates.
    let (headers, controls) = get_json(&router, "/v1/controls?limit=10&offset=110", &token).await;
    assert_eq!(header_usize(&headers, "x-total-count"), 120);
    assert_eq!(controls.as_array().unwrap().len(), 10);
    let (headers, shared) =
        get_json(&router, "/v1/controls?requirement=shared_evidence", &token).await;
    assert_eq!(header_usize(&headers, "x-total-count"), 60);
    assert_eq!(shared.as_array().unwrap().len(), 50);
    let (_, summary) = get_json(&router, "/v1/controls/summary", &token).await;
    assert_eq!(summary["total"], 120);
    assert_eq!(summary["distinct_frameworks"], 2);
    assert_eq!(summary["distinct_requirements"], 2);
    // shared_evidence is only used by FW-A controls here, other_evidence
    // only by FW-B, so nothing is shared across frameworks.
    assert_eq!(summary["shared_requirements"], 0);
    let (_, summary_a) = get_json(&router, "/v1/controls/summary?framework=FW-A", &token).await;
    assert_eq!(summary_a["total"], 60);
    assert_eq!(
        summary_a["requirement_coverage"].as_array().unwrap().len(),
        2
    );

    // Evidence: filtering happens before the limit; older rows reachable.
    let (headers, type_b) = get_json(
        &router,
        "/v1/evidence?evidence_type=type.b&limit=10",
        &token,
    )
    .await;
    assert_eq!(header_usize(&headers, "x-total-count"), 50);
    assert_eq!(type_b.as_array().unwrap().len(), 10);
    let (_, oldest) = get_json(
        &router,
        "/v1/evidence?evidence_type=type.b&limit=10&offset=40",
        &token,
    )
    .await;
    assert_eq!(oldest.as_array().unwrap().len(), 10);
    assert_eq!(oldest[9]["id"], "evidence-0");
    let (headers, all_evidence) = get_json(&router, "/v1/evidence", &token).await;
    assert_eq!(header_usize(&headers, "x-total-count"), 250);
    assert_eq!(all_evidence.as_array().unwrap().len(), 50);

    // Manual evidence paginates too.
    let (headers, manual) = get_json(&router, "/v1/evidence/manual?limit=25&page=3", &token).await;
    assert_eq!(header_usize(&headers, "x-total-count"), 75);
    assert_eq!(manual.as_array().unwrap().len(), 25);

    // Compression + ETag revalidation on list GETs.
    let plain = get(&router, "/v1/controls?limit=100", &token, &[]).await;
    assert_eq!(plain.status(), StatusCode::OK);
    assert_eq!(
        plain.headers().get(header::CACHE_CONTROL).unwrap(),
        "private, no-cache"
    );
    let etag = plain
        .headers()
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let plain_len = body_bytes(plain).await.len();
    assert!(plain_len > 1024);

    let gz = get(
        &router,
        "/v1/controls?limit=100",
        &token,
        &[("accept-encoding", "gzip")],
    )
    .await;
    assert_eq!(gz.headers().get(header::CONTENT_ENCODING).unwrap(), "gzip");
    let gz_bytes = body_bytes(gz).await;
    assert!(
        gz_bytes.len() < plain_len,
        "gzip {} should beat plain {}",
        gz_bytes.len(),
        plain_len
    );
    let mut decoded = String::new();
    GzDecoder::new(&gz_bytes[..])
        .read_to_string(&mut decoded)
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&decoded)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        100
    );

    let revalidated = get(
        &router,
        "/v1/controls?limit=100",
        &token,
        &[("if-none-match", &etag)],
    )
    .await;
    assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
    assert!(body_bytes(revalidated).await.is_empty());

    // Sensitive endpoints stay no-store and uncompressed.
    let me = get(
        &router,
        "/v1/auth/me",
        &token,
        &[("accept-encoding", "gzip")],
    )
    .await;
    assert_eq!(me.status(), StatusCode::OK);
    assert_eq!(me.headers().get(header::CACHE_CONTROL).unwrap(), "no-store");
    assert!(me.headers().get(header::CONTENT_ENCODING).is_none());
}
