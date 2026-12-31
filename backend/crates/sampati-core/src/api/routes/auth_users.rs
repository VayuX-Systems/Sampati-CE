use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use chrono::DateTime;
use cookie::{Cookie, SameSite};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::api::AppState;
use crate::api::auth::{
    AuthUser, authenticate, client_ip_from_request, forwarded_headers_trusted, rate_limit_user,
    record_session, require_min_role, revoke_recorded_sessions,
};
use crate::api::error::ApiError;
use crate::core::audit::append_audit_event;
use crate::core::security::{
    Role, TokenClaims, create_access_token, create_access_token_with_version, hash_password,
    hash_password_async, validate_email, verify_dummy_password_async, verify_password_async,
};
use crate::db::{now_iso, parse_dt, parse_opt_dt};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserOut {
    pub id: String,
    pub org_id: String,
    pub default_entity_id: String,
    pub email: String,
    pub full_name: String,
    pub role: String,
    pub is_active: bool,
    pub last_login_at: Option<DateTime<chrono::Utc>>,
    pub created_at: DateTime<chrono::Utc>,
}

#[derive(Debug, Deserialize)]
pub struct BootstrapRequest {
    pub org_name: String,
    pub entity_name: String,
    #[serde(default = "default_industry")]
    pub industry: String,
    /// Two-letter country code for the primary entity. Defaults to IN
    /// for older clients; the first-run form asks explicitly and the
    /// value can be corrected later in Settings (#141).
    #[serde(default = "default_country")]
    pub country: String,
    pub admin_email: String,
    pub admin_name: String,
    /// Framework chosen during setup to headline the dashboard (#128).
    #[serde(default)]
    pub focus_framework: Option<String>,
    pub admin_password: String,
}

fn default_industry() -> String {
    "Technology".to_string()
}

fn default_country() -> String {
    "IN".to_string()
}

/// Normalise and validate a two-letter country code (ISO 3166-1 alpha-2
/// shape). Stored on the entity and shown on reports, so a typo here
/// must be rejected instead of silently saved.
pub fn normalize_country(raw: &str) -> Result<String, String> {
    let code = raw.trim().to_ascii_uppercase();
    if code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()) {
        Ok(code)
    } else {
        Err("Country must be a two-letter code such as IN, AE or US".to_string())
    }
}

fn session_expires_at_iso(expires_at: i64) -> String {
    DateTime::from_timestamp(expires_at, 0)
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339()
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub email: String,
    pub full_name: String,
    pub password: String,
    #[serde(default = "default_role")]
    pub role: String,
}

fn default_role() -> String {
    "viewer".to_string()
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserRequest {
    pub role: Option<String>,
    pub is_active: Option<bool>,
    pub full_name: Option<String>,
    pub new_password: Option<String>,
}

fn slugify(raw: &str) -> String {
    let mut s: String = raw
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let trimmed = s.trim_matches('-').to_string();
    if trimmed.is_empty() {
        format!("tenant-{}", &Uuid::new_v4().to_string()[..8])
    } else {
        trimmed
    }
}

pub(crate) fn build_named_cookie(
    state: &AppState,
    name: &str,
    token: &str,
    max_age_secs: i64,
) -> String {
    Cookie::build((name.to_string(), token.to_string()))
        .path("/")
        .http_only(true)
        .secure(state.settings.auth_cookie_secure)
        .same_site(SameSite::Lax)
        .max_age(cookie::time::Duration::seconds(max_age_secs))
        .build()
        .to_string()
}

fn build_session_cookie(state: &AppState, token: &str, max_age_secs: i64) -> String {
    build_named_cookie(
        state,
        &state.settings.auth_cookie_name.clone(),
        token,
        max_age_secs,
    )
}

/// Body for bootstrap, login and password change. The session token
/// itself is deliberately absent: it travels only in the HttpOnly
/// cookie, so page scripts, response logs and browser storage never
/// hold a copy. Non-browser clients read the Set-Cookie header.
fn session_body(user: UserOut, claims: &TokenClaims) -> serde_json::Value {
    json!({
        "session_expires_at": session_expires_at_iso(claims.exp),
        "user": user,
    })
}

fn user_agent(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
}

pub(crate) fn query_user_out(
    conn: &rusqlite::Connection,
    user_id: &str,
) -> Result<UserOut, ApiError> {
    conn.query_row(
        "SELECT id, org_id, default_entity_id, email, full_name, role, is_active, last_login_at, created_at
         FROM users WHERE id = ?1",
        params![user_id],
        |r| {
            Ok(UserOut {
                id: r.get(0)?,
                org_id: r.get(1)?,
                default_entity_id: r.get(2)?,
                email: r.get(3)?,
                full_name: r.get(4)?,
                role: r.get(5)?,
                is_active: r.get::<_, i64>(6)? != 0,
                last_login_at: parse_opt_dt(r.get(7)?),
                created_at: parse_dt(&r.get::<_, String>(8)?),
            })
        },
    )
    .optional()
    .map_err(|e| ApiError::internal(format!("Failed querying user: {e}")))?
    .ok_or_else(|| ApiError::not_found("User not found"))
}

#[allow(clippy::too_many_arguments)]
pub fn bootstrap_admin_in_db(
    conn: &rusqlite::Connection,
    org_name: &str,
    entity_name: &str,
    industry: &str,
    country: &str,
    admin_email: &str,
    admin_name: &str,
    admin_password: &str,
) -> Result<(UserOut, String), String> {
    let existing_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .map_err(|e| format!("Failed checking bootstrap state: {e}"))?;
    if existing_count > 0 {
        return Err("ALREADY_BOOTSTRAPPED".to_string());
    }

    validate_email(admin_email).map_err(|_| "Valid admin email address is required".to_string())?;
    let password_hash = hash_password(admin_password)?;
    bootstrap_admin_in_db_with_hash(
        conn,
        org_name,
        entity_name,
        industry,
        country,
        admin_email,
        admin_name,
        &password_hash,
    )
}

/// Bootstrap with a password hash computed by the caller. Async callers hash
/// via `hash_password_async` before taking the database lock, so Argon2 never
/// runs on an async executor thread or while holding the lock. The synchronous
/// `bootstrap_admin_in_db` wrapper remains for the CLI bootstrap path, which
/// is not on an async executor.
#[allow(clippy::too_many_arguments)]
pub fn bootstrap_admin_in_db_with_hash(
    conn: &rusqlite::Connection,
    org_name: &str,
    entity_name: &str,
    industry: &str,
    country: &str,
    admin_email: &str,
    admin_name: &str,
    password_hash: &str,
) -> Result<(UserOut, String), String> {
    let existing_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .map_err(|e| format!("Failed checking bootstrap state: {e}"))?;
    if existing_count > 0 {
        return Err("ALREADY_BOOTSTRAPPED".to_string());
    }

    let clean_email = validate_email(admin_email)
        .map_err(|_| "Valid admin email address is required".to_string())?;
    let country = normalize_country(country)?;
    let password_hash = password_hash.to_string();

    let org_id = Uuid::new_v4().to_string();
    let entity_id = Uuid::new_v4().to_string();
    let user_id = Uuid::new_v4().to_string();
    let now = now_iso();

    let org_slug = format!("{}-{}", slugify(org_name), &org_id[..6]);
    let ent_slug = format!("{}-{}", slugify(entity_name), &entity_id[..6]);

    conn.execute(
        "INSERT INTO organizations (id, name, slug, plan, edition, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'community', 'ce', ?4, ?4)",
        params![&org_id, org_name.trim(), &org_slug, &now],
    )
    .map_err(|e| format!("Failed creating organization: {e}"))?;

    conn.execute(
        "INSERT INTO entities (id, org_id, name, slug, industry, country, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![
            &entity_id,
            &org_id,
            entity_name.trim(),
            &ent_slug,
            industry.trim(),
            &country,
            &now
        ],
    )
    .map_err(|e| format!("Failed creating entity: {e}"))?;

    conn.execute(
        "INSERT INTO users (id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, sso_subject, last_login_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'admin', 1, NULL, ?7, ?7, ?7)",
        params![&user_id, &org_id, &entity_id, &clean_email, admin_name.trim(), &password_hash, &now],
    )
    .map_err(|e| format!("Failed creating admin user: {e}"))?;

    append_audit_event(
        conn,
        &org_id,
        Some(&entity_id),
        &clean_email,
        "auth.bootstrap",
        &user_id,
        json!({"email": clean_email, "org_name": org_name.trim()}),
    )?;

    let user = UserOut {
        id: user_id.clone(),
        org_id,
        default_entity_id: entity_id,
        email: clean_email,
        full_name: admin_name.trim().to_string(),
        role: "admin".to_string(),
        is_active: true,
        last_login_at: Some(parse_dt(&now)),
        created_at: parse_dt(&now),
    };
    Ok((user, user_id))
}

/// Reset an admin password from the local command line. This is the
/// owner-only recovery path: it is only reachable by someone who can run
/// the binary against the instance database (server/container access),
/// never over the network. Bumping `token_version` revokes every session
/// issued before the reset. With no email, the single admin account is
/// reset; with several admins the caller must name one.
pub fn reset_admin_password_in_db(
    conn: &rusqlite::Connection,
    admin_email: Option<&str>,
    new_password: &str,
) -> Result<UserOut, String> {
    let password_hash = hash_password(new_password)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, org_id, default_entity_id, email FROM users
             WHERE role = 'admin' AND (?1 IS NULL OR email = ?1)
             ORDER BY created_at ASC",
        )
        .map_err(|e| format!("Failed looking up admin account: {e}"))?;
    let clean_email = admin_email.map(|e| e.trim().to_ascii_lowercase());
    let admins: Vec<(String, String, String, String)> = stmt
        .query_map(params![clean_email.as_deref()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map_err(|e| format!("Failed listing admin accounts: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed reading admin accounts: {e}"))?;
    drop(stmt);
    let (user_id, org_id, entity_id, email) = match admins.len() {
        0 => {
            return Err(match &clean_email {
                Some(e) => format!("No admin account found for '{e}'"),
                None => "No admin account exists yet: complete first-run setup first".to_string(),
            });
        }
        1 => admins.into_iter().next().expect("one admin"),
        _ => {
            return Err(
                "More than one admin account exists: pass --email to choose which one to reset"
                    .to_string(),
            );
        }
    };
    let now = now_iso();
    conn.execute(
        "UPDATE users SET password_hash = ?1, token_version = token_version + 1,
         is_active = 1, updated_at = ?2 WHERE id = ?3",
        params![&password_hash, &now, &user_id],
    )
    .map_err(|e| format!("Failed resetting admin password: {e}"))?;
    revoke_recorded_sessions(conn, &user_id, None);
    append_audit_event(
        conn,
        &org_id,
        Some(&entity_id),
        "local-cli",
        "auth.password_reset_cli",
        &user_id,
        json!({"email": email}),
    )?;
    query_user_out(conn, &user_id).map_err(|e| e.detail)
}

pub async fn auth_status(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let conn = state.db.lock();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .map_err(|e| ApiError::internal(format!("Failed checking auth status: {e}")))?;
    // Framework names only (bundled pack names are public) so the
    // first-run setup form can offer a focus-framework picker (#128).
    let available_frameworks: Vec<String> = conn
        .prepare("SELECT DISTINCT framework FROM controls ORDER BY framework")
        .and_then(|mut stmt| {
            stmt.query_map([], |r| r.get::<_, String>(0))
                .map(|rows| rows.filter_map(Result::ok).collect())
        })
        .unwrap_or_default();
    Ok(Json(json!({
        "bootstrapped": count > 0,
        "available_frameworks": available_frameworks,
        "edition": state.extensions.edition(),
        "capabilities": state.extensions.capabilities(),
        "workspace": if state.settings.demo_workspace { "demo" } else { "primary" },
        "demo_available": state.settings.demo_mode_enabled
            && !state.settings.demo_workspace
            && crate::core::demo::demo_dir_problem(&state.settings).is_none(),
    })))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn verify_bootstrap_token(
    settings: &crate::config::Settings,
    req_headers: &HeaderMap,
) -> Result<(), ApiError> {
    let expected = settings
        .bootstrap_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match expected {
        Some(expected) => {
            let provided = req_headers
                .get("x-bootstrap-token")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .unwrap_or("");
            if !constant_time_eq(expected.as_bytes(), provided.as_bytes()) {
                return Err(ApiError::unauthorized(
                    "Valid bootstrap token required: enter the SAMPATI_BOOTSTRAP_TOKEN value from the installer .env file",
                ));
            }
            Ok(())
        }
        // Fail closed in production: without a configured token the first
        // visitor could claim the admin account, so refuse bootstrap and
        // pre-setup demo mutations until the owner sets one. Already
        // bootstrapped instances are unaffected (this gate only runs
        // before setup). Development/test keep the token optional.
        None if matches!(settings.env.as_str(), "production" | "staging") => {
            Err(ApiError::unauthorized(
                "Bootstrap is locked: SAMPATI_BOOTSTRAP_TOKEN is not configured on this instance. Set it in the installer .env file and restart, then enter that value here",
            ))
        }
        None => Ok(()),
    }
}

pub async fn bootstrap(
    State(state): State<AppState>,
    connect_info: Option<
        axum::extract::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    >,
    req_headers: HeaderMap,
    Json(req): Json<BootstrapRequest>,
) -> Result<impl IntoResponse, ApiError> {
    // Bootstrap-token guessing gets the same per-client throttle as
    // login: a handful of attempts per window, then wait.
    let peer_ip = connect_info.map(|ext| ext.0.0.ip());
    let client_ip = if forwarded_headers_trusted(&state.settings, peer_ip, &req_headers) {
        client_ip_from_request(peer_ip, &req_headers, &state.settings.trusted_proxies)
    } else {
        client_ip_from_request(peer_ip, &req_headers, &[])
    };
    if let Err(retry_after) = state
        .rate_limiter
        .allow(&format!("bootstrap:{client_ip}"), 10, 300)
    {
        return Err(ApiError::too_many_requests(
            "Too many setup attempts. Try again later.",
            retry_after,
        ));
    }
    verify_bootstrap_token(&state.settings, &req_headers)?;
    // Hash off the async executor, before taking the database lock.
    let password_hash = hash_password_async(req.admin_password.clone())
        .await
        .map_err(ApiError::bad_request)?;
    let focus_framework = req
        .focus_framework
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let user = {
        let conn = state.db.lock();
        if let Some(fw) = &focus_framework {
            let exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM controls WHERE framework = ?1)",
                    params![fw],
                    |r| r.get::<_, i64>(0),
                )
                .map(|v| v != 0)
                .unwrap_or(false);
            if !exists {
                return Err(ApiError::bad_request(format!(
                    "Unknown framework '{fw}': choose one of the installed compliance packs"
                )));
            }
        }
        let created = match bootstrap_admin_in_db_with_hash(
            &conn,
            &req.org_name,
            &req.entity_name,
            &req.industry,
            &req.country,
            &req.admin_email,
            &req.admin_name,
            &password_hash,
        ) {
            Ok((u, _)) => u,
            Err(e) if e == "ALREADY_BOOTSTRAPPED" => {
                return Err(ApiError::conflict("Instance is already bootstrapped"));
            }
            Err(e) => return Err(ApiError::bad_request(e)),
        };
        if let Some(fw) = &focus_framework {
            let _ = conn.execute(
                "UPDATE entities SET focus_framework = ?1 WHERE id = ?2",
                params![fw, &created.default_entity_id],
            );
        }
        created
    };

    let (token, claims) = create_access_token(
        &user.id,
        &user.org_id,
        &user.default_entity_id,
        Role::Admin,
        &user.email,
        &state.settings.jwt_secret,
        state.settings.jwt_expire_minutes,
    )
    .map_err(ApiError::internal)?;

    {
        let conn = state.db.lock();
        record_session(&conn, &claims, Some(&client_ip), user_agent(&req_headers));
    }
    let cookie_str = build_session_cookie(&state, &token, state.settings.jwt_expire_minutes * 60);
    let mut headers = HeaderMap::new();
    if let Ok(hv) = HeaderValue::from_str(&cookie_str) {
        headers.insert(header::SET_COOKIE, hv);
    }

    Ok((
        StatusCode::CREATED,
        headers,
        Json(session_body(user, &claims)),
    ))
}

pub async fn login(
    State(state): State<AppState>,
    connect_info: Option<
        axum::extract::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    >,
    req_headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let email = req.email.trim().to_ascii_lowercase();
    let peer_ip = connect_info.map(|ext| ext.0.0.ip());
    // Behind the dashboard proxy the peer is the proxy itself; the
    // real client address comes from X-Forwarded-For only when that
    // peer is a configured trusted proxy (the bundled compose files
    // trust the private compose network the dashboard runs on).
    let client_ip = if forwarded_headers_trusted(&state.settings, peer_ip, &req_headers) {
        client_ip_from_request(peer_ip, &req_headers, &state.settings.trusted_proxies)
    } else {
        client_ip_from_request(peer_ip, &req_headers, &[])
    };
    // Throttle per (client, account) and per client across accounts.
    // There is deliberately no account-only bucket: one would let an
    // attacker lock the admin out from anywhere by failing logins
    // against the admin address, which is exactly the lockout attack
    // this limit must not enable. The admin signing in from their own
    // address is never affected by failures from another address.
    let rl_key = format!("login:{client_ip}:{email}");
    let ip_rl_key = format!("login-ip:{client_ip}");

    if let Some(retry_after) = state.rate_limiter.retry_after(
        &rl_key,
        state.settings.login_rate_limit_max,
        state.settings.login_rate_limit_window_seconds,
    ) {
        return Err(ApiError::too_many_requests(
            "Too many failed login attempts. Try again later.",
            retry_after,
        ));
    }
    if let Some(retry_after) = state.rate_limiter.retry_after(
        &ip_rl_key,
        state.settings.login_rate_limit_max.saturating_mul(5),
        state.settings.login_rate_limit_window_seconds,
    ) {
        return Err(ApiError::too_many_requests(
            "Too many failed login attempts. Try again later.",
            retry_after,
        ));
    }
    // Oversized inputs never reach Argon2 or the database lookup;
    // they still count as a failed attempt.
    if email.len() > 254 || req.password.chars().count() > 1024 {
        state
            .rate_limiter
            .record_failure(&rl_key, state.settings.login_rate_limit_window_seconds);
        state
            .rate_limiter
            .record_failure(&ip_rl_key, state.settings.login_rate_limit_window_seconds);
        return Err(ApiError::unauthorized("Invalid email or password"));
    }

    let user_rec = {
        let conn = state.db.lock();
        conn.query_row(
            "SELECT id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, created_at, token_version
             FROM users WHERE email = ?1",
            params![&email],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)? != 0,
                    parse_dt(&r.get::<_, String>(8)?),
                    r.get::<_, i64>(9)?,
                ))
            },
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("Login query error: {e}")))?
    };

    let Some((
        id,
        org_id,
        entity_id,
        u_email,
        full_name,
        pwd_hash,
        role_str,
        is_active,
        created_at,
        token_version,
    )) = user_rec
    else {
        // Same Argon2 work as a real account: no enumeration timing signal.
        verify_dummy_password_async(req.password.clone())
            .await
            .map_err(ApiError::internal)?;
        state
            .rate_limiter
            .record_failure(&rl_key, state.settings.login_rate_limit_window_seconds);
        state
            .rate_limiter
            .record_failure(&ip_rl_key, state.settings.login_rate_limit_window_seconds);
        return Err(ApiError::unauthorized("Invalid email or password"));
    };

    let pwd_ok = if is_active {
        verify_password_async(req.password.clone(), pwd_hash.clone())
            .await
            .map_err(ApiError::internal)?
    } else {
        verify_dummy_password_async(req.password.clone())
            .await
            .map_err(ApiError::internal)?;
        false
    };
    if !pwd_ok {
        state
            .rate_limiter
            .record_failure(&rl_key, state.settings.login_rate_limit_window_seconds);
        state
            .rate_limiter
            .record_failure(&ip_rl_key, state.settings.login_rate_limit_window_seconds);
        return Err(ApiError::unauthorized("Invalid email or password"));
    }

    state.rate_limiter.clear(&rl_key);
    let role = Role::parse(&role_str).map_err(|_| ApiError::internal("Invalid role in DB"))?;
    let now = now_iso();

    {
        let conn = state.db.lock();
        conn.execute(
            "UPDATE users SET last_login_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![&now, &id],
        )
        .map_err(|e| ApiError::internal(format!("Failed updating last login: {e}")))?;

        let _ = append_audit_event(
            &conn,
            &org_id,
            Some(&entity_id),
            &u_email,
            "auth.login",
            &id,
            json!({"email": u_email}),
        );
    }

    let (token, claims) = create_access_token_with_version(
        &id,
        &org_id,
        &entity_id,
        role,
        &u_email,
        &state.settings.jwt_secret,
        state.settings.jwt_expire_minutes,
        token_version,
    )
    .map_err(ApiError::internal)?;

    {
        let conn = state.db.lock();
        record_session(&conn, &claims, Some(&client_ip), user_agent(&req_headers));
    }
    let user = UserOut {
        id,
        org_id,
        default_entity_id: entity_id,
        email: u_email,
        full_name,
        role: role_str,
        is_active,
        last_login_at: Some(parse_dt(&now)),
        created_at,
    };

    let cookie_str = build_session_cookie(&state, &token, state.settings.jwt_expire_minutes * 60);
    let mut headers = HeaderMap::new();
    if let Ok(hv) = HeaderValue::from_str(&cookie_str) {
        headers.insert(header::SET_COOKIE, hv);
    }

    Ok((StatusCode::OK, headers, Json(session_body(user, &claims))))
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    if let Ok(user) = authenticate(&state, &headers) {
        let conn = state.db.lock();
        let now = now_iso();
        let exp_iso = DateTime::from_timestamp(user.expires_at, 0)
            .unwrap_or_else(chrono::Utc::now)
            .to_rfc3339();
        let _ = conn.execute(
            "INSERT OR IGNORE INTO revoked_tokens (jti, org_id, user_id, expires_at, revoked_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![&user.jti, &user.org_id, &user.id, &exp_iso, &now],
        );
        let _ = conn.execute(
            "UPDATE user_sessions SET revoked_at = ?1 WHERE jti = ?2 AND revoked_at IS NULL",
            params![&now, &user.jti],
        );
        let _ = append_audit_event(
            &conn,
            &user.org_id,
            Some(&user.entity_id),
            &user.email,
            "auth.logout",
            &user.id,
            json!({}),
        );
    }

    let cookie_str = build_session_cookie(&state, "", 0);
    let mut resp_headers = HeaderMap::new();
    if let Ok(hv) = HeaderValue::from_str(&cookie_str) {
        resp_headers.insert(header::SET_COOKIE, hv);
    }
    Ok((StatusCode::OK, resp_headers, Json(json!({ "ok": true }))))
}

pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ChangePasswordRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let auth_user: AuthUser = authenticate(&state, &headers)?;
    // A stolen session must not get unlimited guesses at the current
    // password through this endpoint.
    rate_limit_user(&state, &auth_user, "change-password", 10, 300)?;
    let current_hash: String = {
        let conn = state.db.lock();
        conn.query_row(
            "SELECT password_hash FROM users WHERE id = ?1 AND org_id = ?2",
            params![&auth_user.id, &auth_user.org_id],
            |r| r.get(0),
        )
        .map_err(|e| ApiError::internal(format!("Failed reading current password: {e}")))?
    };

    let cur_ok = verify_password_async(req.current_password.clone(), current_hash.clone())
        .await
        .map_err(ApiError::internal)?;
    if !cur_ok {
        return Err(ApiError::bad_request("Current password is incorrect"));
    }

    let new_hash = hash_password_async(req.new_password.clone())
        .await
        .map_err(ApiError::bad_request)?;

    let (user, new_token_version) = {
        let conn = state.db.lock();

        let now = now_iso();
        // Bumping token_version revokes every other session; only the
        // fresh token issued below (carrying the new version) survives.
        let new_token_version: i64 = conn
            .query_row(
                "UPDATE users SET password_hash = ?1, token_version = token_version + 1, updated_at = ?2
                 WHERE id = ?3 RETURNING token_version",
                params![&new_hash, &now, &auth_user.id],
                |r| r.get(0),
            )
            .map_err(|e| ApiError::internal(format!("Failed updating password: {e}")))?;

        let exp_iso = DateTime::from_timestamp(auth_user.expires_at, 0)
            .unwrap_or_else(chrono::Utc::now)
            .to_rfc3339();
        let _ = conn.execute(
            "INSERT OR IGNORE INTO revoked_tokens (jti, org_id, user_id, expires_at, revoked_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![&auth_user.jti, &auth_user.org_id, &auth_user.id, &exp_iso, &now],
        );
        let _ = append_audit_event(
            &conn,
            &auth_user.org_id,
            Some(&auth_user.entity_id),
            &auth_user.email,
            "auth.change_password",
            &auth_user.id,
            json!({}),
        );
        (query_user_out(&conn, &auth_user.id)?, new_token_version)
    };

    let (token, claims) = create_access_token_with_version(
        &user.id,
        &user.org_id,
        &user.default_entity_id,
        auth_user.role,
        &user.email,
        &state.settings.jwt_secret,
        state.settings.jwt_expire_minutes,
        new_token_version,
    )
    .map_err(ApiError::internal)?;

    {
        let conn = state.db.lock();
        // Every other recorded session dies with the password change;
        // only the fresh session issued here survives.
        revoke_recorded_sessions(&conn, &auth_user.id, Some(&claims.jti));
        record_session(&conn, &claims, None, user_agent(&headers));
    }
    let cookie_str = build_session_cookie(&state, &token, state.settings.jwt_expire_minutes * 60);
    let mut resp_headers = HeaderMap::new();
    if let Ok(hv) = HeaderValue::from_str(&cookie_str) {
        resp_headers.insert(header::SET_COOKIE, hv);
    }

    Ok((
        StatusCode::OK,
        resp_headers,
        Json(session_body(user, &claims)),
    ))
}

/// Where this user is signed in. Only live sessions are listed;
/// `current` marks the session making the request. Sessions issued
/// before recording existed have no row and cannot be listed, but
/// sign-out-everywhere still revokes them.
pub async fn list_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let auth_user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let mut stmt = conn
        .prepare(
            "SELECT jti, client_ip, user_agent, created_at, last_seen_at, expires_at
             FROM user_sessions
             WHERE user_id = ?1 AND org_id = ?2 AND revoked_at IS NULL
               AND expires_at > ?3
             ORDER BY last_seen_at DESC",
        )
        .map_err(|e| ApiError::internal(format!("Failed listing sessions: {e}")))?;
    let rows = stmt
        .query_map(params![&auth_user.id, &auth_user.org_id, now_iso()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })
        .map_err(|e| ApiError::internal(format!("Failed listing sessions: {e}")))?;
    let mut sessions = Vec::new();
    for row in rows {
        let (jti, client_ip, agent, created_at, last_seen_at, expires_at) =
            row.map_err(|e| ApiError::internal(format!("Failed reading session: {e}")))?;
        sessions.push(json!({
            "id": jti,
            "current": jti == auth_user.jti,
            "client_ip": client_ip,
            "user_agent": agent,
            "created_at": created_at,
            "last_seen_at": last_seen_at,
            "expires_at": expires_at,
        }));
    }
    Ok(Json(json!({ "sessions": sessions })))
}

/// Revoke one of this user's sessions by id. Revoking the current
/// session is allowed and behaves like signing out here.
pub async fn revoke_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let auth_user = authenticate(&state, &headers)?;
    let now = now_iso();
    let revoked = {
        let conn = state.db.lock();
        let row: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT expires_at, revoked_at FROM user_sessions
                 WHERE jti = ?1 AND user_id = ?2 AND org_id = ?3",
                params![&session_id, &auth_user.id, &auth_user.org_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| ApiError::internal(format!("Failed reading session: {e}")))?;
        let Some((expires_at, revoked_at)) = row else {
            return Err(ApiError::not_found("Session not found"));
        };
        if revoked_at.is_none() {
            let _ = conn.execute(
                "UPDATE user_sessions SET revoked_at = ?1 WHERE jti = ?2",
                params![&now, &session_id],
            );
            let _ = conn.execute(
                "INSERT OR IGNORE INTO revoked_tokens
                    (jti, org_id, user_id, expires_at, revoked_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    &session_id,
                    &auth_user.org_id,
                    &auth_user.id,
                    &expires_at,
                    &now
                ],
            );
            let _ = append_audit_event(
                &conn,
                &auth_user.org_id,
                Some(&auth_user.entity_id),
                &auth_user.email,
                "auth.session_revoke",
                &session_id,
                json!({ "current": session_id == auth_user.jti }),
            );
        }
        revoked_at.is_none()
    };
    let mut resp_headers = HeaderMap::new();
    if session_id == auth_user.jti
        && let Ok(hv) = HeaderValue::from_str(&build_session_cookie(&state, "", 0))
    {
        resp_headers.insert(header::SET_COOKIE, hv);
    }
    Ok((
        StatusCode::OK,
        resp_headers,
        Json(json!({ "ok": true, "revoked": revoked })),
    ))
}

/// Sign out everywhere: bump the session generation so every token
/// issued so far stops working at once, including this one and any
/// issued before sessions were recorded, and clear the cookie here.
pub async fn revoke_all_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let auth_user = authenticate(&state, &headers)?;
    {
        let conn = state.db.lock();
        conn.execute(
            "UPDATE users SET token_version = token_version + 1, updated_at = ?1
             WHERE id = ?2 AND org_id = ?3",
            params![now_iso(), &auth_user.id, &auth_user.org_id],
        )
        .map_err(|e| ApiError::internal(format!("Failed revoking sessions: {e}")))?;
        revoke_recorded_sessions(&conn, &auth_user.id, None);
        let _ = append_audit_event(
            &conn,
            &auth_user.org_id,
            Some(&auth_user.entity_id),
            &auth_user.email,
            "auth.session_revoke_all",
            &auth_user.id,
            json!({}),
        );
    }
    let mut resp_headers = HeaderMap::new();
    if let Ok(hv) = HeaderValue::from_str(&build_session_cookie(&state, "", 0)) {
        resp_headers.insert(header::SET_COOKIE, hv);
    }
    Ok((StatusCode::OK, resp_headers, Json(json!({ "ok": true }))))
}

pub async fn me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let auth_user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let user = query_user_out(&conn, &auth_user.id)?;
    let mut value = serde_json::to_value(&user)
        .map_err(|e| ApiError::internal(format!("Failed serializing user: {e}")))?;
    // The browser session cookie is HttpOnly, so the dashboard cannot
    // read the token expiry itself. Reporting it here lets the UI warn
    // before the session ends instead of discarding work silently (#141).
    if let Some(obj) = value.as_object_mut() {
        obj.insert(
            "session_expires_at".to_string(),
            json!(session_expires_at_iso(auth_user.expires_at)),
        );
    }
    Ok(Json(value))
}

/// Organisation details shown on reports. Editable after first-run
/// setup so a setup typo never becomes permanent (#141).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizationProfile {
    pub org_name: String,
    pub entity_name: String,
    pub industry: String,
    pub country: String,
}

fn query_organization_profile(
    conn: &rusqlite::Connection,
    org_id: &str,
    entity_id: &str,
) -> Result<OrganizationProfile, ApiError> {
    conn.query_row(
        "SELECT o.name, e.name, e.industry, e.country
         FROM organizations o JOIN entities e ON e.org_id = o.id
         WHERE o.id = ?1 AND e.id = ?2",
        params![org_id, entity_id],
        |r| {
            Ok(OrganizationProfile {
                org_name: r.get(0)?,
                entity_name: r.get(1)?,
                industry: r.get(2)?,
                country: r.get(3)?,
            })
        },
    )
    .optional()
    .map_err(|e| ApiError::internal(format!("Failed querying organization profile: {e}")))?
    .ok_or_else(|| ApiError::not_found("Organization profile not found"))
}

pub async fn get_organization_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<OrganizationProfile>, ApiError> {
    let auth_user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    Ok(Json(query_organization_profile(
        &conn,
        &auth_user.org_id,
        &auth_user.entity_id,
    )?))
}

pub async fn update_organization_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<OrganizationProfile>,
) -> Result<Json<OrganizationProfile>, ApiError> {
    let auth_user = authenticate(&state, &headers)?;
    require_min_role(&auth_user, Role::Admin)?;
    let org_name = req.org_name.trim();
    let entity_name = req.entity_name.trim();
    let industry = req.industry.trim();
    if org_name.is_empty() || org_name.chars().count() > 200 {
        return Err(ApiError::bad_request(
            "Organization name is required (maximum 200 characters)",
        ));
    }
    if entity_name.is_empty() || entity_name.chars().count() > 200 {
        return Err(ApiError::bad_request(
            "Entity name is required (maximum 200 characters)",
        ));
    }
    if industry.is_empty() || industry.chars().count() > 100 {
        return Err(ApiError::bad_request(
            "Industry is required (maximum 100 characters)",
        ));
    }
    let country = normalize_country(&req.country).map_err(ApiError::bad_request)?;
    let conn = state.db.lock();
    let now = now_iso();
    let org_rows = conn
        .execute(
            "UPDATE organizations SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![org_name, &now, &auth_user.org_id],
        )
        .map_err(|e| ApiError::internal(format!("Failed updating organization: {e}")))?;
    let entity_rows = conn
        .execute(
            "UPDATE entities SET name = ?1, industry = ?2, country = ?3, updated_at = ?4
             WHERE id = ?5 AND org_id = ?6",
            params![
                entity_name,
                industry,
                &country,
                &now,
                &auth_user.entity_id,
                &auth_user.org_id
            ],
        )
        .map_err(|e| ApiError::internal(format!("Failed updating entity: {e}")))?;
    if org_rows == 0 || entity_rows == 0 {
        return Err(ApiError::not_found("Organization profile not found"));
    }
    let _ = append_audit_event(
        &conn,
        &auth_user.org_id,
        Some(&auth_user.entity_id),
        &auth_user.email,
        "organization.profile_update",
        &auth_user.org_id,
        json!({
            "org_name": org_name,
            "entity_name": entity_name,
            "industry": industry,
            "country": country,
        }),
    );
    Ok(Json(query_organization_profile(
        &conn,
        &auth_user.org_id,
        &auth_user.entity_id,
    )?))
}

pub async fn list_users(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<UserOut>>, ApiError> {
    let auth_user = authenticate(&state, &headers)?;
    let conn = state.db.lock();
    let mut stmt = conn
        .prepare(
            "SELECT id, org_id, default_entity_id, email, full_name, role, is_active, last_login_at, created_at
             FROM users WHERE org_id = ?1 ORDER BY created_at ASC",
        )
        .map_err(|e| ApiError::internal(format!("Failed preparing user list query: {e}")))?;
    let users = stmt
        .query_map(params![&auth_user.org_id], |r| {
            Ok(UserOut {
                id: r.get(0)?,
                org_id: r.get(1)?,
                default_entity_id: r.get(2)?,
                email: r.get(3)?,
                full_name: r.get(4)?,
                role: r.get(5)?,
                is_active: r.get::<_, i64>(6)? != 0,
                last_login_at: parse_opt_dt(r.get(7)?),
                created_at: parse_dt(&r.get::<_, String>(8)?),
            })
        })
        .map_err(|e| ApiError::internal(format!("Failed iterating users: {e}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| ApiError::internal(format!("Failed decoding users: {e}")))?;
    Ok(Json(users))
}

pub async fn create_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateUserRequest>,
) -> Result<(StatusCode, Json<UserOut>), ApiError> {
    let auth_user = authenticate(&state, &headers)?;
    require_min_role(&auth_user, Role::Admin)?;
    if state.extensions.edition() == "community" {
        return Err(ApiError::new(
            StatusCode::PAYMENT_REQUIRED,
            "Multi-user RBAC is an Enterprise Edition feature. Community Edition supports a single local admin.",
        ));
    }
    let role = Role::parse(&req.role).map_err(ApiError::bad_request)?;
    let email =
        validate_email(&req.email).map_err(|_| ApiError::bad_request("Valid email is required"))?;
    let password_hash = hash_password_async(req.password.clone())
        .await
        .map_err(ApiError::bad_request)?;

    let conn = state.db.lock();
    state
        .extensions
        .on_before_create_user(&conn, &auth_user.org_id)
        .map_err(|(status, msg)| ApiError::new(status, msg))?;
    let exists: Option<String> = conn
        .query_row(
            "SELECT id FROM users WHERE email = ?1",
            params![&email],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ApiError::internal(format!("User check failed: {e}")))?;
    if exists.is_some() {
        return Err(ApiError::conflict(format!(
            "User with email '{email}' already exists"
        )));
    }

    let id = Uuid::new_v4().to_string();
    let now = now_iso();
    conn.execute(
        "INSERT INTO users (id, org_id, default_entity_id, email, full_name, password_hash, role, is_active, sso_subject, last_login_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, NULL, NULL, ?8, ?8)",
        params![
            &id,
            &auth_user.org_id,
            &auth_user.entity_id,
            &email,
            req.full_name.trim(),
            &password_hash,
            role.as_str(),
            &now
        ],
    )
    .map_err(|e| ApiError::internal(format!("Failed creating user: {e}")))?;

    let _ = append_audit_event(
        &conn,
        &auth_user.org_id,
        Some(&auth_user.entity_id),
        &auth_user.email,
        "users.create",
        &id,
        json!({"email": email, "role": role.as_str()}),
    );

    Ok((StatusCode::CREATED, Json(query_user_out(&conn, &id)?)))
}

pub async fn update_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(target_id): Path<String>,
    Json(req): Json<UpdateUserRequest>,
) -> Result<Json<UserOut>, ApiError> {
    let auth_user = authenticate(&state, &headers)?;
    require_min_role(&auth_user, Role::Admin)?;
    if state.extensions.edition() == "community" && (req.role.is_some() || req.is_active.is_some())
    {
        return Err(ApiError::new(
            StatusCode::PAYMENT_REQUIRED,
            "Multi-user RBAC is an Enterprise Edition feature. Community Edition supports a single local admin.",
        ));
    }
    // Hash off the async executor, before taking the database lock.
    let precomputed_hash = match req.new_password.clone() {
        Some(raw_pwd) => Some(
            hash_password_async(raw_pwd)
                .await
                .map_err(ApiError::bad_request)?,
        ),
        None => None,
    };

    let conn = state.db.lock();
    let target = query_user_out(&conn, &target_id)?;
    if target.org_id != auth_user.org_id {
        return Err(ApiError::not_found("User not found"));
    }

    let next_role = match req.role {
        Some(ref r) => Role::parse(r).map_err(ApiError::bad_request)?,
        None => Role::parse(&target.role).map_err(ApiError::internal)?,
    };
    let next_active = req.is_active.unwrap_or(target.is_active);
    let next_name = req
        .full_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&target.full_name)
        .to_string();

    if target.role == "admin" && target.is_active && (next_role != Role::Admin || !next_active) {
        let active_admins: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM users WHERE org_id = ?1 AND role = 'admin' AND is_active = 1",
                params![&auth_user.org_id],
                |r| r.get(0),
            )
            .map_err(|e| ApiError::internal(format!("Failed counting admins: {e}")))?;
        if active_admins <= 1 {
            return Err(ApiError::bad_request(
                "Cannot demote or deactivate the last active admin",
            ));
        }
    }

    let now = now_iso();
    if let Some(new_hash) = precomputed_hash {
        conn.execute(
            "UPDATE users SET role = ?1, is_active = ?2, full_name = ?3, password_hash = ?4, token_version = token_version + 1, updated_at = ?5 WHERE id = ?6 AND org_id = ?7",
            params![
                next_role.as_str(),
                if next_active { 1i64 } else { 0i64 },
                &next_name,
                &new_hash,
                &now,
                &target_id,
                &auth_user.org_id
            ],
        )
        .map_err(|e| ApiError::internal(format!("Failed updating user password: {e}")))?;
        revoke_recorded_sessions(&conn, &target_id, None);
        let _ = append_audit_event(
            &conn,
            &auth_user.org_id,
            Some(&auth_user.entity_id),
            &auth_user.email,
            "users.reset_password",
            &target_id,
            json!({"target_email": target.email}),
        );
    } else {
        conn.execute(
            "UPDATE users SET role = ?1, is_active = ?2, full_name = ?3, updated_at = ?4 WHERE id = ?5 AND org_id = ?6",
            params![
                next_role.as_str(),
                if next_active { 1i64 } else { 0i64 },
                &next_name,
                &now,
                &target_id,
                &auth_user.org_id
            ],
        )
        .map_err(|e| ApiError::internal(format!("Failed updating user: {e}")))?;
    }

    let _ = append_audit_event(
        &conn,
        &auth_user.org_id,
        Some(&auth_user.entity_id),
        &auth_user.email,
        "users.update",
        &target_id,
        json!({"role": next_role.as_str(), "is_active": next_active}),
    );

    Ok(Json(query_user_out(&conn, &target_id)?))
}
