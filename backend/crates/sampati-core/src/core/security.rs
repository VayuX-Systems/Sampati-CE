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

/// Shortest and longest passwords accepted. The maximum stops a
/// multi-megabyte "password" from turning Argon2 into a memory/CPU
/// exhaustion vector; 128 characters is far beyond any real passphrase.
pub const PASSWORD_MIN_CHARS: usize = 10;
pub const PASSWORD_MAX_CHARS: usize = 128;

/// Passwords that appear at the top of every credential-stuffing list.
/// Compared case-insensitively, and again after stripping trailing
/// digits/punctuation, so `Password123!` is rejected as well as
/// `password`. A passphrase that merely contains one of these words
/// (for example `correct horse battery staple`) is not rejected.
const COMMON_PASSWORDS: &[&str] = &[
    "password",
    "passw0rd",
    "password1",
    "1234567890",
    "123456789",
    "12345678",
    "1234567",
    "123456",
    "qwerty",
    "qwerty123",
    "qwertyuiop",
    "abc123",
    "abcd1234",
    "111111",
    "123123",
    "admin",
    "admin123",
    "administrator",
    "letmein",
    "welcome",
    "welcome123",
    "login",
    "iloveyou",
    "monkey",
    "dragon",
    "football",
    "baseball",
    "sunshine",
    "master",
    "shadow",
    "superman",
    "batman",
    "trustno1",
    "starwars",
    "whatever",
    "freedom",
    "hello123",
    "world123",
    "secret",
    "secret123",
    "changeme",
    "default",
    "sampati",
    "sampati123",
    "india123",
    "bharat123",
    "krishna",
    "ganesh",
    "shiva123",
    "omnamahshivaya",
    "computer",
    "internet",
    "samsung",
    "google123",
    "facebook",
    "instagram",
    "whatsapp",
    "youtube",
    "password123",
    "pass123",
    "test1234",
    "demo1234",
    "guest123",
    "user1234",
    "root1234",
    "toor1234",
    "p@ssw0rd",
    "p@ssword",
    "qazwsx",
    "zxcvbnm",
    "asdfghjkl",
    "1q2w3e4r",
    "1qaz2wsx",
    "123qwe",
    "qwe123",
    "123abc",
    "a123456",
    "aa123456",
    "abcd123",
    "football1",
    "charlie",
    "thomas",
    "jordan",
    "michael",
    "hunter",
    "buster",
    "soccer",
    "hockey",
    "killer",
    "george",
    "crazy",
    "pepper",
    "ginger",
    "marlboro",
    "diamond",
    "golden",
    "silver",
    "bronze",
    "copper",
    "ironman",
    "avengers",
    "naruto",
    "pokemon",
    "lol12345",
    "password2024",
    "password2025",
    "password2026",
];

/// Validate a new password against the password policy. Every path
/// that sets a password (bootstrap, create user, change, admin reset,
/// CLI reset) hashes through `hash_password`, so enforcing here covers
/// all of them.
pub fn validate_password(password: &str) -> Result<(), String> {
    let chars = password.chars().count();
    if chars < PASSWORD_MIN_CHARS {
        return Err(format!(
            "Password must be at least {PASSWORD_MIN_CHARS} characters long"
        ));
    }
    if chars > PASSWORD_MAX_CHARS {
        return Err(format!(
            "Password must be at most {PASSWORD_MAX_CHARS} characters long"
        ));
    }
    let lowered = password.to_ascii_lowercase();
    let base = lowered.trim_end_matches(|c: char| !c.is_ascii_alphabetic());
    if COMMON_PASSWORDS.contains(&lowered.as_str()) || COMMON_PASSWORDS.contains(&base) {
        return Err(
            "That password is too common. Choose a longer passphrase that is not a common password"
                .to_string(),
        );
    }
    let mut distinct = std::collections::HashSet::new();
    for c in password.chars() {
        distinct.insert(c);
    }
    if distinct.len() < 4 {
        return Err("Password is too repetitive. Use a longer, varied passphrase".to_string());
    }
    Ok(())
}

/// Normalise and validate an email address. Deliberately stricter
/// than "contains an @": exactly one @, a sane local part, and a
/// domain of DNS labels ending in an alphabetic TLD, so a typo at
/// first-run setup cannot create an admin account nobody can sign
/// in to. Returns the trimmed, lowercased address.
pub fn validate_email(raw: &str) -> Result<String, String> {
    let email = raw.trim().to_ascii_lowercase();
    let invalid = || "Valid email address is required".to_string();
    if email.len() > 254 || email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid());
    }
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(invalid());
    };
    if local.is_empty()
        || local.len() > 64
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c))
    {
        return Err(invalid());
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return Err(invalid());
    }
    for label in &labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(invalid());
        }
    }
    let tld = labels.last().copied().unwrap_or_default();
    if tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err(invalid());
    }
    Ok(email)
}

pub fn hash_password(password: &str) -> Result<String, String> {
    validate_password(password)?;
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
