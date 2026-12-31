use axum::http::{HeaderMap, header};
use cookie::Cookie;
use rusqlite::{OptionalExtension, params};

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::core::security::{Role, decode_access_token};
use crate::db::TenantScope;

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: String,
    pub org_id: String,
    pub entity_id: String,
    pub role: Role,
    pub email: String,
    pub full_name: String,
    pub jti: String,
    pub expires_at: i64,
}

impl AuthUser {
    pub fn scope(&self) -> TenantScope {
        TenantScope {
            org_id: self.org_id.clone(),
            entity_id: self.entity_id.clone(),
        }
    }
}

pub fn extract_bearer_or_cookie(headers: &HeaderMap, cookie_name: &str) -> (Option<String>, bool) {
    if let Some(auth_val) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        let trimmed = auth_val.trim();
        if let Some(tok) = trimmed
            .strip_prefix("Bearer ")
            .or_else(|| trimmed.strip_prefix("bearer "))
        {
            let t = tok.trim();
            if !t.is_empty() {
                return (Some(t.to_string()), false);
            }
        }
    }

    if let Some(cookie_hdr) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for raw_c in cookie_hdr.split(';') {
            if let Ok(c) = Cookie::parse(raw_c.trim())
                && c.name() == cookie_name
            {
                let v = c.value().trim();
                if !v.is_empty() {
                    return (Some(v.to_string()), true);
                }
            }
        }
    }

    (None, false)
}

pub fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<AuthUser, ApiError> {
    let (maybe_token, _) = extract_bearer_or_cookie(headers, &state.settings.auth_cookie_name);
    let token = maybe_token.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;

    let claims = decode_access_token(&token, &state.settings.jwt_secret)
        .map_err(|_| ApiError::unauthorized("Invalid or expired session token"))?;

    let conn = state.db.lock();

    let revoked: Option<String> = conn
        .query_row(
            "SELECT jti FROM revoked_tokens WHERE jti = ?1",
            params![&claims.jti],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("Token revocation lookup failed: {e}")))?;

    if revoked.is_some() {
        return Err(ApiError::unauthorized("Session token has been revoked"));
    }

    let row: Option<(String, String, String, String, String, i64, i64)> = conn
        .query_row(
            "SELECT org_id, default_entity_id, email, full_name, role, is_active, token_version FROM users WHERE id = ?1",
            params![&claims.sub],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("User lookup failed: {e}")))?;

    let (org_id, mut entity_id, email, full_name, role_str, is_active, token_version) =
        row.ok_or_else(|| ApiError::unauthorized("Authenticated user no longer exists"))?;

    if claims.token_version != token_version {
        // Password was reset or changed after this token was issued:
        // every older session is revoked, not just the current one.
        return Err(ApiError::unauthorized(
            "Session token has been revoked: the password was reset or changed",
        ));
    }
    if is_active == 0 {
        return Err(ApiError::unauthorized("User account is inactive"));
    }
    if org_id != claims.org_id {
        return Err(ApiError::unauthorized("Token tenant mismatch"));
    }
    let mut role = Role::parse(&role_str)
        .map_err(|_| ApiError::unauthorized("User has invalid role configuration"))?;

    // Enterprise multi-client: the active-client selection replaces
    // the default entity (and role) for this request only. Community
    // hooks return None, so CE behaviour is unchanged.
    if let Some((active_entity, active_role)) = state.extensions.resolve_active_entity(
        &conn,
        headers,
        &claims.sub,
        &org_id,
        &entity_id,
        role,
    ) {
        entity_id = active_entity;
        role = active_role;
    }

    Ok(AuthUser {
        id: claims.sub,
        org_id,
        entity_id,
        role,
        email,
        full_name,
        jti: claims.jti,
        expires_at: claims.exp,
    })
}

pub fn require_min_role(user: &AuthUser, required: Role) -> Result<(), ApiError> {
    if user.role < required {
        return Err(ApiError::forbidden(format!(
            "Role '{}' required for this operation",
            required.as_str()
        )));
    }
    Ok(())
}

fn parse_trusted_proxies(raw: &str) -> Vec<std::net::IpAddr> {
    raw.split(',')
        .filter_map(|entry| entry.trim().parse::<std::net::IpAddr>().ok())
        .collect()
}

pub fn client_ip_from_request(
    peer_ip: Option<std::net::IpAddr>,
    headers: &HeaderMap,
    trusted_proxies_raw: Option<&str>,
) -> String {
    let trusted = trusted_proxies_raw
        .map(parse_trusted_proxies)
        .unwrap_or_default();

    if let Some(peer) = peer_ip
        && trusted.contains(&peer)
        && let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
    {
        // Walk right-to-left skipping trusted proxy hops to prevent spoofed XFF prefixes.
        let hops: Vec<std::net::IpAddr> = xff
            .split(',')
            .filter_map(|s| s.trim().parse::<std::net::IpAddr>().ok())
            .collect();
        if let Some(client) = hops.into_iter().rev().find(|ip| !trusted.contains(ip)) {
            return client.to_string();
        }
    }

    peer_ip
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string())
}

pub fn client_ip_from_headers(headers: &HeaderMap) -> String {
    let trusted_raw = std::env::var("SAMPATI_TRUSTED_PROXIES").ok();
    client_ip_from_request(None, headers, trusted_raw.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::net::IpAddr;

    #[test]
    fn test_client_ip_ignores_spoofed_xff_from_untrusted_peer() {
        let peer: IpAddr = "203.0.113.5".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("198.51.100.1"));
        assert_eq!(
            client_ip_from_request(Some(peer), &headers, Some("10.0.0.1")),
            "203.0.113.5"
        );
        // Wildcard or garbage in SAMPATI_TRUSTED_PROXIES fails closed.
        assert_eq!(
            client_ip_from_request(Some(peer), &headers, Some("*")),
            "203.0.113.5"
        );
    }

    #[test]
    fn test_client_ip_trusted_proxy_uses_rightmost_untrusted_hop() {
        let proxy: IpAddr = "10.0.0.1".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("192.0.2.99, 198.51.100.42, 10.0.0.2"),
        );
        assert_eq!(
            client_ip_from_request(Some(proxy), &headers, Some("10.0.0.1, 10.0.0.2")),
            "198.51.100.42"
        );
    }
}
