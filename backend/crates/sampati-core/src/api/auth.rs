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

    let row: Option<(String, String, String, String, String, i64)> = conn
        .query_row(
            "SELECT org_id, default_entity_id, email, full_name, role, is_active FROM users WHERE id = ?1",
            params![&claims.sub],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("User lookup failed: {e}")))?;

    let (org_id, entity_id, email, full_name, role_str, is_active) =
        row.ok_or_else(|| ApiError::unauthorized("Authenticated user no longer exists"))?;

    if is_active == 0 {
        return Err(ApiError::unauthorized("User account is inactive"));
    }
    if org_id != claims.org_id {
        return Err(ApiError::unauthorized("Token tenant mismatch"));
    }
    let role = Role::parse(&role_str)
        .map_err(|_| ApiError::unauthorized("User has invalid role configuration"))?;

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

pub fn client_ip_from_headers(headers: &HeaderMap) -> String {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
        && let Some(first) = xff.split(',').next()
    {
        let clean = first.trim();
        if !clean.is_empty() {
            return clean.to_string();
        }
    }
    "127.0.0.1".to_string()
}
