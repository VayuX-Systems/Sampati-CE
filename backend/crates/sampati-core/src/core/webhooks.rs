use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use crate::db::compat::{OptionalExtension, params};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use reqwest::{Client, Url, redirect::Policy};
use sha2::Sha256;
use uuid::Uuid;

use crate::core::crypto::{KeyRing, decrypt_secret_for_org};
use crate::db::{Database, now_iso};

const MAX_ATTEMPTS: i64 = 5;

fn allowed_ip(ip: IpAddr, private_ok: bool, local_http: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_loopback() {
                return local_http;
            }
            if v4.is_private() {
                return private_ok;
            }
            let [a, b, c, _] = v4.octets();
            !(v4.is_unspecified()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
                || a == 0
                || a >= 224
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 0 && c == 2)
                || (a == 192 && b == 88 && c == 99)
                || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                || (a == 203 && b == 0 && c == 113))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return allowed_ip(IpAddr::V4(v4), private_ok, local_http);
            }
            if v6.segments() == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254] {
                return false;
            }
            if v6.is_loopback() {
                return local_http;
            }
            if v6.is_unspecified() || v6.is_multicast() || v6.is_unicast_link_local() {
                return false;
            }
            if v6.segments()[0] == 0x2001 && v6.segments()[1] == 0x0db8 {
                return false;
            }
            if v6.segments()[0] == 0x2002 || (v6.segments()[0] == 0x2001 && v6.segments()[1] == 0) {
                return false;
            }
            if (v6.segments()[0] & 0xfe00) == 0xfc00 {
                return private_ok;
            }
            // Only globally allocated IPv6 unicast addresses by default.
            (v6.segments()[0] & 0xe000) == 0x2000
        }
    }
}

async fn destination(raw: &str) -> Result<(Url, SocketAddr), String> {
    let url = Url::parse(raw).map_err(|_| "Invalid webhook URL".to_string())?;
    let private_ok = std::env::var("SAMPATI_WEBHOOK_ALLOW_PRIVATE")
        .ok()
        .as_deref()
        == Some("true");
    let local_http = std::env::var("SAMPATI_WEBHOOK_ALLOW_LOCAL_HTTP")
        .ok()
        .as_deref()
        == Some("true");
    let host = url
        .host_str()
        .ok_or("Webhook URL needs a host")?
        .trim_start_matches('[')
        .trim_end_matches(']');
    if (url.scheme() != "https" && !(local_http && url.scheme() == "http"))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || raw.len() > 2048
    {
        return Err("Webhook URL must be HTTPS without credentials or fragment".into());
    }
    let port = url.port_or_known_default().ok_or("Invalid webhook port")?;
    let resolved: Vec<SocketAddr> = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| "Webhook DNS timed out".to_string())?
    .map_err(|_| "Webhook DNS resolution failed".to_string())?
    .take(33)
    .collect();
    if resolved.is_empty()
        || resolved.len() > 32
        || resolved
            .iter()
            .any(|addr| !allowed_ip(addr.ip(), private_ok, local_http))
    {
        return Err("Webhook DNS returned a disallowed address".into());
    }
    if url.scheme() == "http" && !resolved.iter().all(|addr| addr.ip().is_loopback()) {
        return Err("HTTP webhooks require a loopback destination".into());
    }
    Ok((url, resolved[0]))
}

pub async fn validate_destination(raw: &str) -> Result<Url, String> {
    destination(raw).await.map(|(url, _)| url)
}

pub fn sign(secret: &str, event_id: &str, timestamp: i64, body: &[u8]) -> Result<String, String> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|e| e.to_string())?;
    mac.update(format!("v1.{timestamp}.{event_id}.").as_bytes());
    mac.update(body);
    Ok(format!("v1={}", hex::encode(mac.finalize().into_bytes())))
}

struct Claimed {
    id: String,
    token: String,
    number: i64,
    event_id: String,
    payload: String,
    url: String,
    secret: String,
}

fn claim(db: &Database, keyring: &KeyRing) -> Result<Option<Claimed>, String> {
    let conn = db.lock();
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| e.to_string())?;
    let result = (|| -> Result<Option<Claimed>, String> {
        let now = now_iso();
        let row: Option<(String, i64, String, String, String, String, String)> = conn.query_row(
            "SELECT d.id, d.attempts, e.id, e.payload_json, s.destination_url, s.secret_id, s.org_id
             FROM webhook_deliveries d JOIN webhook_events e ON e.id = d.event_id
             JOIN webhook_subscriptions s ON s.id = d.subscription_id
             WHERE s.enabled = 1 AND ((d.status = 'pending' AND d.next_attempt_at <= ?1)
                OR (d.status = 'leased' AND d.lease_until <= ?1))
             ORDER BY d.next_attempt_at, d.id LIMIT 1", params![&now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
            .optional().map_err(|e| e.to_string())?;
        let Some((id, attempts, event_id, payload, url, secret_id, org_id)) = row else {
            return Ok(None);
        };
        if attempts >= MAX_ATTEMPTS {
            conn.execute("UPDATE webhook_attempts SET outcome = 'abandoned' WHERE delivery_id = ?1 AND outcome = 'started'",
                params![&id]).map_err(|e| e.to_string())?;
            conn.execute("UPDATE webhook_deliveries SET status = 'failed', finished_at = ?1, lease_token = NULL, lease_until = NULL WHERE id = ?2",
                params![&now, &id]).map_err(|e| e.to_string())?;
            return Ok(None);
        }
        let secret = decrypt_secret_for_org(&conn, &org_id, &secret_id, keyring)?;
        let token = Uuid::new_v4().to_string();
        let lease = (Utc::now() + chrono::Duration::seconds(30)).to_rfc3339();
        conn.execute("UPDATE webhook_attempts SET outcome = 'abandoned' WHERE delivery_id = ?1 AND outcome = 'started'",
            params![&id]).map_err(|e| e.to_string())?;
        let updated = conn.execute("UPDATE webhook_deliveries SET status = 'leased', attempts = attempts + 1,
            lease_token = ?1, lease_until = ?2 WHERE id = ?3 AND ((status = 'pending' AND next_attempt_at <= ?4)
            OR (status = 'leased' AND lease_until <= ?4))", params![&token, &lease, &id, &now])
            .map_err(|e| e.to_string())?;
        if updated != 1 {
            return Err("Webhook claim changed unexpectedly".into());
        }
        conn.execute("INSERT INTO webhook_attempts (id, delivery_id, attempt_number, attempted_at, outcome) VALUES (?1, ?2, ?3, ?4, 'started')",
            params![Uuid::new_v4().to_string(), &id, attempts + 1, &now]).map_err(|e| e.to_string())?;
        Ok(Some(Claimed {
            id,
            token,
            number: attempts + 1,
            event_id,
            payload,
            url,
            secret,
        }))
    })();
    match result {
        Ok(item) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            Ok(item)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

struct Outcome {
    status: Option<u16>,
    retry_after: Option<u64>,
    retry: bool,
    label: &'static str,
}

async fn send(item: &Claimed) -> Outcome {
    let (url, addr) = match destination(&item.url).await {
        Ok(v) => v,
        Err(_) => {
            return Outcome {
                status: None,
                retry_after: None,
                retry: false,
                label: "destination_rejected",
            };
        }
    };
    let host = url
        .host_str()
        .expect("validated URL host")
        .trim_start_matches('[')
        .trim_end_matches(']');
    let client = match Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(10))
        .resolve(host, addr)
        .build()
    {
        Ok(v) => v,
        Err(_) => {
            return Outcome {
                status: None,
                retry_after: None,
                retry: true,
                label: "client_error",
            };
        }
    };
    let body = item.payload.as_bytes().to_vec();
    if body.len() > 16 * 1024 {
        return Outcome {
            status: None,
            retry_after: None,
            retry: false,
            label: "payload_too_large",
        };
    }
    let timestamp = Utc::now().timestamp();
    let signature = match sign(&item.secret, &item.event_id, timestamp, &body) {
        Ok(v) => v,
        Err(_) => {
            return Outcome {
                status: None,
                retry_after: None,
                retry: false,
                label: "signing_error",
            };
        }
    };
    let response = client
        .post(url)
        .header("content-type", "application/json")
        .header("x-sampati-event-id", &item.event_id)
        .header("x-sampati-timestamp", timestamp.to_string())
        .header("x-sampati-signature", signature)
        .body(body)
        .send()
        .await;
    match response {
        Err(_) => Outcome {
            status: None,
            retry_after: None,
            retry: true,
            label: "transport_error",
        },
        Ok(resp) => {
            let code = resp.status().as_u16();
            let hint = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| {
                    v.parse::<u64>().ok().or_else(|| {
                        chrono::DateTime::parse_from_rfc2822(v)
                            .ok()
                            .map(|date| (date.timestamp() - Utc::now().timestamp()).max(1) as u64)
                    })
                })
                .map(|v| v.clamp(1, 3600));
            if (200..300).contains(&code) {
                Outcome {
                    status: Some(code),
                    retry_after: None,
                    retry: false,
                    label: "succeeded",
                }
            } else if code == 408 || code == 409 || code == 425 || code == 429 || code >= 500 {
                Outcome {
                    status: Some(code),
                    retry_after: hint,
                    retry: true,
                    label: "temporary_http_failure",
                }
            } else {
                Outcome {
                    status: Some(code),
                    retry_after: None,
                    retry: false,
                    label: "permanent_http_failure",
                }
            }
        }
    }
}

fn finish(db: &Database, item: &Claimed, outcome: Outcome) -> Result<(), String> {
    let conn = db.lock();
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        let active: bool = conn.query_row("SELECT 1 FROM webhook_deliveries WHERE id = ?1 AND status = 'leased' AND lease_token = ?2",
            params![&item.id, &item.token], |_| Ok(true)).optional().map_err(|e| e.to_string())?.unwrap_or(false);
        if !active {
            return Ok(());
        }
        let terminal =
            outcome.label == "succeeded" || !outcome.retry || item.number >= MAX_ATTEMPTS;
        let status = if outcome.label == "succeeded" {
            "succeeded"
        } else if terminal {
            "failed"
        } else {
            "pending"
        };
        let delay = outcome
            .retry_after
            .unwrap_or((5u64 << item.number.min(9)).min(3600));
        let due = (Utc::now() + chrono::Duration::seconds(delay as i64)).to_rfc3339();
        let finished = if terminal { Some(now_iso()) } else { None };
        conn.execute(
            "UPDATE webhook_deliveries SET status = ?1, next_attempt_at = ?2, finished_at = ?3,
            lease_token = NULL, lease_until = NULL WHERE id = ?4 AND lease_token = ?5",
            params![status, due, finished, &item.id, &item.token],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("UPDATE webhook_attempts SET http_status = ?1, outcome = ?2 WHERE delivery_id = ?3 AND attempt_number = ?4",
            params![outcome.status.map(i64::from), outcome.label, &item.id, item.number]).map_err(|e| e.to_string())?;
        Ok(())
    })();
    match result {
        Ok(()) => conn.execute_batch("COMMIT").map_err(|e| e.to_string()),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

fn prune_terminal(db: &Database) -> Result<(), String> {
    let conn = db.lock();
    let cutoff: DateTime<Utc> = Utc::now() - chrono::Duration::days(30);
    let cutoff = cutoff.to_rfc3339();
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        conn.execute("DELETE FROM webhook_attempts WHERE delivery_id IN (SELECT id FROM webhook_deliveries WHERE status IN ('succeeded','failed','disabled') AND finished_at < ?1)", params![&cutoff]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM webhook_deliveries WHERE status IN ('succeeded','failed','disabled') AND finished_at < ?1", params![&cutoff]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM webhook_events WHERE created_at < ?1 AND NOT EXISTS (SELECT 1 FROM webhook_deliveries WHERE event_id = webhook_events.id)", params![&cutoff]).map_err(|e| e.to_string())?;
        Ok(())
    })();
    match result {
        Ok(()) => conn.execute_batch("COMMIT").map_err(|e| e.to_string()),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn spawn_worker(db: Database, keyring: KeyRing) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        let mut cycles = 0u64;
        loop {
            tick.tick().await;
            for _ in 0..16 {
                match claim(&db, &keyring) {
                    Ok(Some(item)) => {
                        let outcome = send(&item).await;
                        if let Err(err) = finish(&db, &item, outcome) {
                            tracing::warn!(error = %err, "Webhook delivery update failed");
                        }
                    }
                    Ok(None) => break,
                    Err(err) => {
                        tracing::warn!(error = %err, "Webhook claim failed");
                        break;
                    }
                }
            }
            cycles += 1;
            if cycles.is_multiple_of(720)
                && let Err(err) = prune_terminal(&db)
            {
                tracing::warn!(error = %err, "Webhook retention failed");
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::crypto::store_encrypted_secret;
    use crate::db::TenantScope;

    #[test]
    fn signature_vector_and_address_policy() {
        let body = br#"{"id":"evt-1","type":"finding.created","created_at":"2023-11-14T22:13:20Z","data":{"finding_id":"f1"}}"#;
        assert_eq!(
            sign("test-secret", "evt-1", 1_700_000_000, body).unwrap(),
            "v1=5caebab082b004f287abd58f67f1ccf25ec6a533c47c97effddc86ce082187d0"
        );
        assert_ne!(
            sign("test-secret", "evt-1", 1_700_000_000, b"tampered").unwrap(),
            sign("test-secret", "evt-1", 1_700_000_000, body).unwrap()
        );
        assert!(!allowed_ip("169.254.169.254".parse().unwrap(), true, false));
        assert!(!allowed_ip("127.0.0.1".parse().unwrap(), false, false));
        assert!(!allowed_ip("10.0.0.1".parse().unwrap(), false, false));
        assert!(allowed_ip("10.0.0.1".parse().unwrap(), true, false));
    }

    #[test]
    fn expired_lease_cannot_overwrite_new_attempt() {
        let db = Database::open_in_memory().unwrap();
        let ring = KeyRing::from_entries(&["v1:test-key".to_string()]).unwrap();
        let scope = TenantScope {
            org_id: "o".into(),
            entity_id: "e".into(),
        };
        let now = now_iso();
        {
            let conn = db.lock();
            conn.execute("INSERT INTO organizations (id,name,slug,created_at,updated_at) VALUES ('o','Org','o',?1,?1)", params![&now]).unwrap();
            conn.execute("INSERT INTO entities (id,org_id,name,slug,created_at,updated_at) VALUES ('e','o','Entity','e',?1,?1)", params![&now]).unwrap();
            let (secret, _) =
                store_encrypted_secret(&conn, &scope, &ring, "signing-secret").unwrap();
            conn.execute("INSERT INTO webhook_subscriptions (id,org_id,entity_id,destination_url,secret_id,events_json,created_at) VALUES ('s','o','e','https://example.test/hook',?1,'[\"finding.created\"]',?2)", params![secret, &now]).unwrap();
            conn.execute("INSERT INTO webhook_events (id,org_id,entity_id,event_type,payload_json,created_at) VALUES ('event','o','e','finding.created','{}',?1)", params![&now]).unwrap();
        }
        let first = claim(&db, &ring).unwrap().unwrap();
        {
            let conn = db.lock();
            conn.execute(
                "UPDATE webhook_deliveries SET lease_until = '2000-01-01T00:00:00Z' WHERE id = ?1",
                params![&first.id],
            )
            .unwrap();
        }
        let second = claim(&db, &ring).unwrap().unwrap();
        finish(
            &db,
            &first,
            Outcome {
                status: Some(204),
                retry_after: None,
                retry: false,
                label: "succeeded",
            },
        )
        .unwrap();
        {
            let conn = db.lock();
            let (status, attempts): (String, i64) = conn
                .query_row(
                    "SELECT status, attempts FROM webhook_deliveries WHERE id = ?1",
                    params![&first.id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!((status.as_str(), attempts), ("leased", 2));
        }
        finish(
            &db,
            &second,
            Outcome {
                status: Some(204),
                retry_after: None,
                retry: false,
                label: "succeeded",
            },
        )
        .unwrap();
        let conn = db.lock();
        let status: String = conn
            .query_row(
                "SELECT status FROM webhook_deliveries WHERE id = ?1",
                params![&first.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status, "succeeded");
        let outcomes: Vec<String> = conn.prepare("SELECT outcome FROM webhook_attempts WHERE delivery_id = ?1 ORDER BY attempt_number").unwrap()
            .query_map(params![&first.id], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(outcomes, vec!["abandoned", "succeeded"]);
    }
}
