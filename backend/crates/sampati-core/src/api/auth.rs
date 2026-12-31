use axum::http::{HeaderMap, header};
use cookie::Cookie;
use rusqlite::{OptionalExtension, params};

use crate::api::AppState;
use crate::api::error::ApiError;
use crate::core::security::{Role, TokenClaims, decode_access_token};
use crate::db::{TenantScope, now_iso, parse_dt};

/// Cookie carrying the demo-workspace session. Separate from the
/// primary session cookie so entering the demo never overwrites the
/// real sign-in, and HttpOnly so page scripts never see the token.
pub const DEMO_COOKIE_NAME: &str = "sampati_demo_session";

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

    // Recorded sessions can be revoked individually from the session
    // list. A token with no row predates session recording (or was
    // issued by an extension); it still authenticates, and
    // sign-out-everywhere kills it via token_version below.
    let session_row: Option<(Option<String>, String)> = conn
        .query_row(
            "SELECT revoked_at, last_seen_at FROM user_sessions WHERE jti = ?1",
            params![&claims.jti],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("Session lookup failed: {e}")))?;
    if let Some((revoked_at, last_seen_at)) = session_row {
        if revoked_at.is_some() {
            return Err(ApiError::unauthorized("Session token has been revoked"));
        }
        // Refresh last-seen at most every five minutes so the session
        // list stays useful without a write on every request.
        if chrono::Utc::now().timestamp() - parse_dt(&last_seen_at).timestamp() > 300 {
            let _ = conn.execute(
                "UPDATE user_sessions SET last_seen_at = ?1 WHERE jti = ?2",
                params![now_iso(), &claims.jti],
            );
        }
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

/// Record an issued session so it shows in the session list and can
/// be revoked on its own. Best-effort at the call site: a failure to
/// record must not lock a correctly authenticated user out, because
/// token_version revocation still covers every session at once.
pub fn record_session(
    conn: &rusqlite::Connection,
    claims: &TokenClaims,
    client_ip: Option<&str>,
    user_agent: Option<&str>,
) {
    let now = now_iso();
    let expires_at = chrono::DateTime::from_timestamp(claims.exp, 0)
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339();
    let agent: Option<String> = user_agent.map(|a| a.chars().take(300).collect());
    let _ = conn.execute(
        "INSERT OR REPLACE INTO user_sessions
            (jti, org_id, user_id, token_version, client_ip, user_agent,
             created_at, last_seen_at, expires_at, revoked_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, NULL)",
        params![
            &claims.jti,
            &claims.org_id,
            &claims.sub,
            claims.token_version,
            client_ip,
            agent.as_deref(),
            &now,
            &expires_at
        ],
    );
}

/// Mark every recorded session of a user revoked (password change or
/// reset, sign-out-everywhere). `except_jti` keeps one session alive,
/// for the fresh token issued by a password change.
pub fn revoke_recorded_sessions(
    conn: &rusqlite::Connection,
    user_id: &str,
    except_jti: Option<&str>,
) {
    let now = now_iso();
    let _ = conn.execute(
        "UPDATE user_sessions SET revoked_at = ?1
         WHERE user_id = ?2 AND revoked_at IS NULL AND (?3 IS NULL OR jti != ?3)",
        params![&now, user_id, except_jti],
    );
}

/// Rate-limit one expensive action for one user. `bucket` names the
/// action class; the budget is per user, so one signed-in user
/// hammering an endpoint cannot exhaust the instance for everyone
/// else, and an org-wide budget caps the total across users.
pub fn rate_limit_user(
    state: &AppState,
    user: &AuthUser,
    bucket: &str,
    max_per_user: usize,
    window_seconds: u64,
) -> Result<(), ApiError> {
    let user_key = format!("{bucket}:user:{}:{}", user.org_id, user.id);
    if let Err(retry_after) = state
        .rate_limiter
        .allow(&user_key, max_per_user, window_seconds)
    {
        return Err(ApiError::too_many_requests(
            "Too many requests. Try again shortly.",
            retry_after,
        ));
    }
    let org_key = format!("{bucket}:org:{}", user.org_id);
    if let Err(retry_after) = state.rate_limiter.allow(
        &org_key,
        max_per_user.saturating_mul(10).max(max_per_user),
        window_seconds,
    ) {
        return Err(ApiError::too_many_requests(
            "Too many requests. Try again shortly.",
            retry_after,
        ));
    }
    Ok(())
}

/// One trusted-proxy entry: a plain IP or a CIDR range. The dashboard
/// container's address on the compose network is not known ahead of
/// time, so operators (and the bundled compose files) name the
/// private range instead of one address. Anything unparseable is
/// ignored: a wildcard or garbage entry fails closed and trusts
/// nobody.
#[derive(Debug, Clone, Copy)]
struct TrustedProxy {
    network: std::net::IpAddr,
    prefix_bits: u32,
}

impl TrustedProxy {
    fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if let Some((addr, prefix)) = raw.split_once('/') {
            let network: std::net::IpAddr = addr.trim().parse().ok()?;
            let prefix_bits: u32 = prefix.trim().parse().ok()?;
            let max_bits = if network.is_ipv4() { 32 } else { 128 };
            if prefix_bits > max_bits {
                return None;
            }
            Some(Self {
                network,
                prefix_bits,
            })
        } else {
            let network: std::net::IpAddr = raw.parse().ok()?;
            let prefix_bits = if network.is_ipv4() { 32 } else { 128 };
            Some(Self {
                network,
                prefix_bits,
            })
        }
    }

    fn contains(&self, ip: &std::net::IpAddr) -> bool {
        let (network_bits, ip_bits) = match (self.network, ip) {
            (std::net::IpAddr::V4(net), std::net::IpAddr::V4(addr)) => {
                (u32::from(net) as u128, u32::from(*addr) as u128)
            }
            (std::net::IpAddr::V6(net), std::net::IpAddr::V6(addr)) => {
                (u128::from(net), u128::from(*addr))
            }
            _ => return false,
        };
        let total_bits = if self.network.is_ipv4() { 32 } else { 128 };
        if self.prefix_bits == 0 {
            return true;
        }
        let shift = total_bits - self.prefix_bits;
        (network_bits >> shift) == (ip_bits >> shift)
    }
}

/// Whether forwarded client headers (X-Forwarded-For,
/// X-Forwarded-Host) on this request may be believed: the direct
/// peer must be a configured trusted proxy, and when a proxy secret
/// is configured the request must present it. The dashboard proxy
/// adds the secret and overwrites X-Forwarded-Host from the real
/// Host header, so a browser client cannot forge either value.
pub fn forwarded_headers_trusted(
    settings: &crate::config::Settings,
    peer_ip: Option<std::net::IpAddr>,
    headers: &HeaderMap,
) -> bool {
    let Some(peer) = peer_ip else {
        return false;
    };
    let trusted = parse_trusted_proxies(&settings.trusted_proxies);
    if !trusted.iter().any(|t| t.contains(&peer)) {
        return false;
    }
    match settings.proxy_secret.as_deref() {
        None => true,
        Some(secret) => {
            let provided = headers
                .get("x-sampati-proxy-secret")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            provided.len() == secret.len()
                && provided
                    .bytes()
                    .zip(secret.bytes())
                    .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                    == 0
        }
    }
}

fn parse_trusted_proxies(entries: &[String]) -> Vec<TrustedProxy> {
    entries
        .iter()
        .filter_map(|e| TrustedProxy::parse(e))
        .collect()
}

/// The real client address for rate limiting. X-Forwarded-For is
/// only honoured when the direct peer is a configured trusted proxy
/// (the dashboard proxy in the bundled deployment); otherwise the
/// peer address itself is the client, so a spoofed header cannot
/// mint fresh rate-limit buckets or frame another address.
pub fn client_ip_from_request(
    peer_ip: Option<std::net::IpAddr>,
    headers: &HeaderMap,
    trusted_proxies: &[String],
) -> String {
    let trusted = parse_trusted_proxies(trusted_proxies);
    let is_trusted = |ip: &std::net::IpAddr| trusted.iter().any(|t| t.contains(ip));

    if let Some(peer) = peer_ip
        && is_trusted(&peer)
        && let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
    {
        // Walk right-to-left skipping trusted proxy hops to prevent spoofed XFF prefixes.
        let hops: Vec<std::net::IpAddr> = xff
            .split(',')
            .filter_map(|s| s.trim().parse::<std::net::IpAddr>().ok())
            .collect();
        if let Some(client) = hops.into_iter().rev().find(|ip| !is_trusted(ip)) {
            return client.to_string();
        }
    }

    peer_ip
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string())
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
            client_ip_from_request(Some(peer), &headers, &["10.0.0.1".to_string()]),
            "203.0.113.5"
        );
        // Wildcard or garbage in SAMPATI_TRUSTED_PROXIES fails closed.
        assert_eq!(
            client_ip_from_request(Some(peer), &headers, &["*".to_string()]),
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
            client_ip_from_request(
                Some(proxy),
                &headers,
                &["10.0.0.1".to_string(), "10.0.0.2".to_string()]
            ),
            "198.51.100.42"
        );
    }

    #[test]
    fn test_client_ip_trusted_proxy_cidr_range() {
        // The dashboard container sits somewhere on the private
        // compose network; naming the range trusts that hop only.
        let proxy: IpAddr = "172.18.0.3".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("198.51.100.42, 172.18.0.2"),
        );
        assert_eq!(
            client_ip_from_request(Some(proxy), &headers, &["172.16.0.0/12".to_string()]),
            "198.51.100.42"
        );
        // A public peer is outside the range: header ignored.
        let public: IpAddr = "203.0.113.9".parse().unwrap();
        assert_eq!(
            client_ip_from_request(Some(public), &headers, &["172.16.0.0/12".to_string()]),
            "203.0.113.9"
        );
    }
}
