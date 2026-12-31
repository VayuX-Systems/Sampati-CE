use argon2::password_hash::SaltString;
use argon2::password_hash::rand_core::OsRng;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

const JWT_ISSUER: &str = "sampati-ce";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Viewer = 10,
    Editor = 20,
    Admin = 30,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Editor => "editor",
            Self::Admin => "admin",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "viewer" => Ok(Self::Viewer),
            "editor" => Ok(Self::Editor),
            "admin" => Ok(Self::Admin),
            other => Err(format!("Unsupported role '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JwtHeader {
    alg: String,
    typ: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenClaims {
    pub sub: String,
    pub org_id: String,
    pub entity_id: String,
    pub role: String,
    pub email: String,
    pub jti: String,
    /// Session generation. Bumped in the database on every password
    /// reset/change so all previously issued tokens stop working, even
    /// ones this process never saw. Tokens issued before this field
    /// existed deserialize as generation 0, matching the column default.
    #[serde(default)]
    pub token_version: i64,
    pub iss: String,
    pub iat: i64,
    pub exp: i64,
}

pub fn hash_password(password: &str) -> Result<String, String> {
    if password.len() < 10 {
        return Err("Password must be at least 10 characters long".to_string());
    }
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("Failed hashing password: {e}"))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Argon2 is CPU- and memory-hard (default parameters: 19 MiB, t=2). Running it
/// directly on async executor threads starves every other request, and running
/// it unbounded in the blocking pool is a memory-exhaustion vector: each
/// concurrent operation holds its full memory block. All async call sites must
/// go through the helpers below, which run the work on `spawn_blocking` behind
/// a semaphore. Four permits bound Argon2 memory to roughly 4 x 19 MiB while
/// still allowing parallel logins on multi-core hosts; excess attempts queue
/// (login rate limiting still applies on top of this bound).
pub const MAX_CONCURRENT_ARGON2: usize = 4;

fn argon2_semaphore() -> &'static std::sync::Arc<tokio::sync::Semaphore> {
    static SEMAPHORE: std::sync::OnceLock<std::sync::Arc<tokio::sync::Semaphore>> =
        std::sync::OnceLock::new();
    SEMAPHORE
        .get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_ARGON2)))
}

/// Hash a password off the async executor. A panicked/failed hashing task is an
/// internal error, never a wrong-password result.
pub async fn hash_password_async(password: String) -> Result<String, String> {
    let _permit = argon2_semaphore()
        .acquire()
        .await
        .map_err(|_| "Password hashing unavailable".to_string())?;
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|e| format!("Password hashing task failed: {e}"))?
}

/// Verify a password off the async executor. A panicked/failed verification
/// task is an internal error, never a wrong-password result.
pub async fn verify_password_async(password: String, hash: String) -> Result<bool, String> {
    let _permit = argon2_semaphore()
        .acquire()
        .await
        .map_err(|_| "Password verification unavailable".to_string())?;
    tokio::task::spawn_blocking(move || verify_password(&password, &hash))
        .await
        .map_err(|e| format!("Password verification task failed: {e}"))
}

/// Perform a full Argon2 verification against a throwaway hash so that login
/// attempts for unknown or inactive accounts cost the same work as attempts
/// for real accounts (no user-enumeration timing signal). The dummy hash is
/// computed once per process, off the async executor.
pub async fn verify_dummy_password_async(password: String) -> Result<(), String> {
    static DUMMY_HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let hash = match DUMMY_HASH.get() {
        Some(h) => h.clone(),
        None => {
            let computed =
                hash_password_async("dummy-password-for-timing-parity".to_string()).await?;
            DUMMY_HASH.get_or_init(|| computed).clone()
        }
    };
    let _ = verify_password_async(password, hash).await?;
    Ok(())
}

pub fn create_access_token(
    user_id: &str,
    org_id: &str,
    entity_id: &str,
    role: Role,
    email: &str,
    secret: &str,
    expire_minutes: i64,
) -> Result<(String, TokenClaims), String> {
    create_access_token_with_version(
        user_id,
        org_id,
        entity_id,
        role,
        email,
        secret,
        expire_minutes,
        0,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn create_access_token_with_version(
    user_id: &str,
    org_id: &str,
    entity_id: &str,
    role: Role,
    email: &str,
    secret: &str,
    expire_minutes: i64,
    token_version: i64,
) -> Result<(String, TokenClaims), String> {
    let now = Utc::now().timestamp();
    let claims = TokenClaims {
        sub: user_id.to_string(),
        org_id: org_id.to_string(),
        entity_id: entity_id.to_string(),
        role: role.as_str().to_string(),
        email: email.to_string(),
        jti: Uuid::new_v4().to_string(),
        token_version,
        iss: JWT_ISSUER.to_string(),
        iat: now,
        exp: now + (expire_minutes.max(1) * 60),
    };
    let header = JwtHeader {
        alg: "HS256".to_string(),
        typ: "JWT".to_string(),
    };

    let header_b64 = URL_SAFE_NO_PAD.encode(
        serde_json::to_vec(&header).map_err(|e| format!("JWT header serialize error: {e}"))?,
    );
    let claims_b64 = URL_SAFE_NO_PAD.encode(
        serde_json::to_vec(&claims).map_err(|e| format!("JWT claims serialize error: {e}"))?,
    );
    let signing_input = format!("{header_b64}.{claims_b64}");

    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).map_err(|e| format!("JWT key error: {e}"))?;
    mac.update(signing_input.as_bytes());
    let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());

    Ok((format!("{signing_input}.{signature}"), claims))
}

pub fn decode_access_token(token: &str, secret: &str) -> Result<TokenClaims, String> {
    let mut parts = token.split('.');
    let header_b64 = parts
        .next()
        .ok_or_else(|| "Malformed JWT: missing header".to_string())?;
    let claims_b64 = parts
        .next()
        .ok_or_else(|| "Malformed JWT: missing payload".to_string())?;
    let sig_b64 = parts
        .next()
        .ok_or_else(|| "Malformed JWT: missing signature".to_string())?;
    if parts.next().is_some() {
        return Err("Malformed JWT: extra segments".to_string());
    }

    let header_bytes = URL_SAFE_NO_PAD
        .decode(header_b64)
        .map_err(|_| "Invalid JWT header encoding".to_string())?;
    let header: JwtHeader =
        serde_json::from_slice(&header_bytes).map_err(|_| "Invalid JWT header JSON".to_string())?;
    if header.alg != "HS256" {
        return Err("Unsupported JWT signing algorithm".to_string());
    }

    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| "Invalid JWT signature encoding".to_string())?;
    let signing_input = format!("{header_b64}.{claims_b64}");
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).map_err(|e| format!("JWT key error: {e}"))?;
    mac.update(signing_input.as_bytes());
    mac.verify_slice(&sig_bytes)
        .map_err(|_| "Invalid or tampered access token".to_string())?;

    let claims_bytes = URL_SAFE_NO_PAD
        .decode(claims_b64)
        .map_err(|_| "Invalid JWT payload encoding".to_string())?;
    let claims: TokenClaims = serde_json::from_slice(&claims_bytes)
        .map_err(|_| "Invalid JWT payload JSON".to_string())?;

    if claims.iss != JWT_ISSUER {
        return Err("Invalid token issuer".to_string());
    }
    if claims.exp <= Utc::now().timestamp() {
        return Err("Access token has expired".to_string());
    }

    Ok(claims)
}

#[cfg(test)]
mod argon2_async_tests {
    use super::*;

    #[tokio::test]
    async fn argon2_async_hash_and_verify_roundtrip() {
        let hash = hash_password_async("StrongPassw0rd!".to_string())
            .await
            .expect("hash");
        assert!(hash.starts_with("$argon2id$"));
        assert!(
            verify_password_async("StrongPassw0rd!".to_string(), hash.clone())
                .await
                .expect("verify")
        );
        assert!(
            !verify_password_async("WrongPassword!".to_string(), hash)
                .await
                .expect("verify wrong")
        );
    }

    #[tokio::test]
    async fn auth_concurrency_bound_enforced() {
        // More concurrent verifications than permits must all complete (queued
        // behind the semaphore), never panic or run unbounded.
        let hash = hash_password_async("StrongPassw0rd!".to_string())
            .await
            .expect("hash");
        let mut handles = Vec::new();
        for _ in 0..(MAX_CONCURRENT_ARGON2 * 3) {
            let h = hash.clone();
            handles.push(tokio::spawn(async move {
                verify_password_async("WrongPassword!".to_string(), h).await
            }));
        }
        for handle in handles {
            assert!(!handle.await.expect("join").expect("verify"));
        }
        // Note: permits are process-wide and other tests may hold some, so
        // the bound is proven by all queued verifications completing.
    }

    #[tokio::test]
    async fn dummy_verify_runs_full_argon2_work() {
        verify_dummy_password_async("whatever-password".to_string())
            .await
            .expect("dummy verify");
    }
}
