use std::collections::HashMap;

use sampati_core::core::audit::append_audit_event;
use sampati_core::core::crypto::{
    KeyRing, decrypt_instance_secrets, rotate_all_secrets, store_encrypted_secret,
};
use sampati_core::core::security::{
    Role, create_access_token, decode_access_token, hash_password, verify_password,
};
use sampati_core::core::storage::{LocalFilesystemStorage, StorageBackend, sanitize_filename};
use sampati_core::db::compat::params;
use sampati_core::db::{Database, TenantScope, now_iso};
use serde_json::json;

fn seed_two_tenants(db: &Database) -> (TenantScope, TenantScope) {
    let conn = db.lock();
    let now = now_iso();
    for (org, ent) in [("org-a", "ent-a"), ("org-b", "ent-b")] {
        conn.execute(
            "INSERT INTO organizations (id, name, slug, plan, edition, created_at, updated_at) VALUES (?1, ?1, ?1, 'community', 'ce', ?2, ?2)",
            sampati_core::db::compat::params![org, &now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at) VALUES (?1, ?2, ?1, ?1, 'Tech', 'IN', ?3, ?3)",
            sampati_core::db::compat::params![ent, org, &now],
        )
        .unwrap();
    }
    (
        TenantScope {
            org_id: "org-a".to_string(),
            entity_id: "ent-a".to_string(),
        },
        TenantScope {
            org_id: "org-b".to_string(),
            entity_id: "ent-b".to_string(),
        },
    )
}

#[test]
fn test_keyring_encryption_and_rotation() {
    let db = Database::open_in_memory().unwrap();
    let (scope_a, _) = seed_two_tenants(&db);

    let ring_v1 = KeyRing::from_entries(&["v1:secret-material-alpha".to_string()]).unwrap();
    let (sid, ver) = {
        let conn = db.lock();
        store_encrypted_secret(&conn, &scope_a, &ring_v1, "super-secret-api-token").unwrap()
    };
    assert_eq!(ver, "v1");

    // Multi-key ring with v2 as primary, v1 retained for decryption
    let ring_v2 = KeyRing::from_entries(&[
        "v2:secret-material-beta".to_string(),
        "v1:secret-material-alpha".to_string(),
    ])
    .unwrap();

    {
        let conn = db.lock();
        let rotated = rotate_all_secrets(&conn, &ring_v2).unwrap();
        assert_eq!(rotated, 1);

        let refs = HashMap::from([("api_token".to_string(), sid.clone())]);
        let decrypted = decrypt_instance_secrets(&conn, &scope_a, &refs, &ring_v2).unwrap();
        assert_eq!(
            decrypted.get("api_token").unwrap(),
            "super-secret-api-token"
        );
    }

    // Even after removing v1 from active keyring, rotated ciphertext decrypts using v2 only
    let ring_v2_only = KeyRing::from_entries(&["v2:secret-material-beta".to_string()]).unwrap();
    let conn = db.lock();
    let refs = HashMap::from([("api_token".to_string(), sid)]);
    let decrypted = decrypt_instance_secrets(&conn, &scope_a, &refs, &ring_v2_only).unwrap();
    assert_eq!(
        decrypted.get("api_token").unwrap(),
        "super-secret-api-token"
    );
}

#[test]
fn test_cross_tenant_secret_isolation() {
    let db = Database::open_in_memory().unwrap();
    let (scope_a, scope_b) = seed_two_tenants(&db);
    let ring = KeyRing::from_entries(&["v1:key-1".to_string()]).unwrap();

    let conn = db.lock();
    let (sid_a, _) = store_encrypted_secret(&conn, &scope_a, &ring, "tenant-a-secret").unwrap();
    let refs = HashMap::from([("token".to_string(), sid_a)]);
    let cross_read = decrypt_instance_secrets(&conn, &scope_b, &refs, &ring);
    assert!(cross_read.is_err());
}

#[test]
fn test_evidence_and_audit_immutability_triggers() {
    let db = Database::open_in_memory().unwrap();
    let (scope_a, _) = seed_two_tenants(&db);
    let conn = db.lock();
    let now = now_iso();

    conn.execute(
        "INSERT INTO evidence (id, org_id, entity_id, plugin_instance_id, schema_version, source_plugin_id, evidence_type, resource_id, resource_name, collection_status, collection_error, raw, normalized, content_hash, supersedes_id, collected_at, created_at)
         VALUES ('ev-1', ?1, ?2, NULL, '1.0.0', 'ref.mock', 'iam', 'u1', 'User 1', 'complete', NULL, '{}', '{}', 'abc', NULL, ?3, ?3)",
        sampati_core::db::compat::params![&scope_a.org_id, &scope_a.entity_id, &now],
    )
    .unwrap();

    let ev_upd = conn.execute(
        "UPDATE evidence SET collection_status = 'partial' WHERE id = 'ev-1'",
        [],
    );
    assert!(
        ev_upd.is_err(),
        "evidence UPDATE must be blocked by trigger"
    );

    let ev_del = conn.execute("DELETE FROM evidence WHERE id = 'ev-1'", []);
    assert!(
        ev_del.is_err(),
        "evidence DELETE must be blocked by trigger"
    );

    let audit_id = append_audit_event(
        &conn,
        &scope_a.org_id,
        Some(&scope_a.entity_id),
        "user-1",
        "test.action",
        "ev-1",
        json!({"api_token": "should-be-redacted", "note": "ok"}),
    )
    .unwrap();

    let stored_meta: String = conn
        .query_row(
            "SELECT metadata_json FROM audit_events WHERE id = ?1",
            sampati_core::db::compat::params![&audit_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!stored_meta.contains("should-be-redacted"));
    assert!(stored_meta.contains("[REDACTED]"));

    let au_upd = conn.execute(
        "UPDATE audit_events SET action = 'tampered' WHERE id = ?1",
        sampati_core::db::compat::params![&audit_id],
    );
    assert!(
        au_upd.is_err(),
        "audit_events UPDATE must be blocked by trigger"
    );

    let au_del = conn.execute(
        "DELETE FROM audit_events WHERE id = ?1",
        sampati_core::db::compat::params![&audit_id],
    );
    assert!(
        au_del.is_err(),
        "audit_events DELETE must be blocked by trigger"
    );
}

#[test]
fn test_filesystem_storage_traversal_guard_and_sanitization() {
    let dir = tempfile::tempdir().unwrap();
    let storage = LocalFilesystemStorage::new(dir.path().to_path_buf()).unwrap();

    assert!(storage.put("../escape.txt", b"bad").is_err());
    assert!(storage.put("/etc/passwd", b"bad").is_err());
    assert!(storage.put("nested/../../escape.txt", b"bad").is_err());

    let hash = storage.put("orgs/a/file.txt", b"sampati-evidence").unwrap();
    assert_eq!(hash.len(), 64);
    assert_eq!(storage.get("orgs/a/file.txt").unwrap(), b"sampati-evidence");
    storage.delete("orgs/a/file.txt").unwrap();
    assert!(storage.get("orgs/a/file.txt").is_err());

    assert_eq!(
        sanitize_filename("../../weird name;rm -rf.pdf"),
        "weird_name_rm_-rf.pdf"
    );
}

#[test]
fn test_argon2id_and_hs256_jwt() {
    assert!(hash_password("short").is_err());
    let hashed = hash_password("StrongPassw0rd!").unwrap();
    assert!(hashed.starts_with("$argon2id$"));
    assert!(verify_password("StrongPassw0rd!", &hashed));
    assert!(!verify_password("WrongPassword!", &hashed));

    let secret = "super-long-jwt-signing-secret-for-tests-123456";
    let (token, claims) = create_access_token(
        "u-1",
        "org-1",
        "ent-1",
        Role::Admin,
        "admin@example.com",
        secret,
        60,
    )
    .unwrap();

    let decoded = decode_access_token(&token, secret).unwrap();
    assert_eq!(decoded.sub, "u-1");
    assert_eq!(decoded.jti, claims.jti);
    assert_eq!(decoded.role, "admin");
    assert!(decode_access_token(&token, "wrong-secret-000000000000000000000").is_err());
}
