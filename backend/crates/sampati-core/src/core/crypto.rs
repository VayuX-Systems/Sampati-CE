use std::collections::HashMap;

use crate::db::compat::{Connection, OptionalExtension, params};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use rand::RngCore;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::db::{TenantScope, now_iso};

#[derive(Clone)]
pub struct KeyRing {
    primary_version: String,
    keys: HashMap<String, [u8; 32]>,
    order: Vec<String>,
}

impl std::fmt::Debug for KeyRing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyRing")
            .field("primary_version", &self.primary_version)
            .field("versions", &self.order)
            .finish()
    }
}

fn derive_aes_key(raw: &str) -> [u8; 32] {
    if let Ok(bytes) = URL_SAFE_NO_PAD.decode(raw)
        && bytes.len() == 32
    {
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        return key;
    }
    if let Ok(bytes) = STANDARD.decode(raw)
        && bytes.len() == 32
    {
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        return key;
    }
    let digest = Sha256::digest(raw.as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn parse_versioned_key(entry: &str, idx: usize) -> (String, [u8; 32]) {
    if let Some((ver, secret)) = entry.split_once(':')
        && !ver.is_empty()
        && !secret.is_empty()
        && ver.len() <= 32
        && ver
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return (ver.to_string(), derive_aes_key(secret));
    }
    (format!("v{}", idx + 1), derive_aes_key(entry))
}

impl KeyRing {
    pub fn from_entries(entries: &[String]) -> Result<Self, String> {
        if entries.is_empty() {
            return Err("At least one encryption key must be configured".to_string());
        }
        let mut keys = HashMap::new();
        let mut order = Vec::new();
        for (idx, entry) in entries.iter().enumerate() {
            let trimmed = entry.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (version, key_bytes) = parse_versioned_key(trimmed, idx);
            if keys.insert(version.clone(), key_bytes).is_none() {
                order.push(version);
            }
        }
        let primary_version = order
            .first()
            .cloned()
            .ok_or_else(|| "No valid encryption keys found".to_string())?;
        Ok(Self {
            primary_version,
            keys,
            order,
        })
    }

    pub fn primary_version(&self) -> &str {
        &self.primary_version
    }

    pub fn encrypt(&self, plaintext: &str) -> Result<(String, String), String> {
        let key = self
            .keys
            .get(&self.primary_version)
            .ok_or_else(|| "Primary encryption key missing".to_string())?;
        let cipher = Aes256Gcm::new_from_slice(key)
            .map_err(|e| format!("Failed initializing cipher: {e}"))?;
        let mut nonce_bytes = [0u8; 12];
        rand::rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext.as_bytes())
            .map_err(|e| format!("Encryption failure: {e}"))?;
        let mut combined = Vec::with_capacity(12 + ciphertext.len());
        combined.extend_from_slice(&nonce_bytes);
        combined.extend_from_slice(&ciphertext);
        Ok((self.primary_version.clone(), STANDARD.encode(combined)))
    }

    pub fn decrypt(&self, key_version: &str, encoded: &str) -> Result<String, String> {
        let combined = STANDARD
            .decode(encoded)
            .map_err(|e| format!("Invalid encrypted payload encoding: {e}"))?;
        if combined.len() < 12 {
            return Err("Encrypted payload is truncated".to_string());
        }
        let (nonce_bytes, ciphertext) = combined.split_at(12);
        let nonce = Nonce::from_slice(nonce_bytes);

        if let Some(key) = self.keys.get(key_version)
            && let Ok(plain) = Aes256Gcm::new_from_slice(key)
                .map_err(|e| e.to_string())
                .and_then(|c| c.decrypt(nonce, ciphertext).map_err(|e| e.to_string()))
        {
            return String::from_utf8(plain).map_err(|e| format!("Invalid UTF-8 plaintext: {e}"));
        }

        for ver in &self.order {
            if ver == key_version {
                continue;
            }
            if let Some(key) = self.keys.get(ver)
                && let Ok(c) = Aes256Gcm::new_from_slice(key)
                && let Ok(plain) = c.decrypt(nonce, ciphertext)
            {
                return String::from_utf8(plain)
                    .map_err(|e| format!("Invalid UTF-8 plaintext: {e}"));
            }
        }

        Err("Unable to decrypt secret with configured encryption keys".to_string())
    }
}

pub fn store_encrypted_secret(
    conn: &Connection,
    scope: &TenantScope,
    keyring: &KeyRing,
    plaintext: &str,
) -> Result<(String, String), String> {
    let (key_version, ciphertext) = keyring.encrypt(plaintext)?;
    let secret_id = Uuid::new_v4().to_string();
    let now = now_iso();
    conn.execute(
        "INSERT INTO encrypted_secrets (id, org_id, entity_id, key_version, ciphertext, rotated_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            &secret_id,
            &scope.org_id,
            &scope.entity_id,
            &key_version,
            &ciphertext,
            &now,
            &now,
            &now
        ],
    )
    .map_err(|e| format!("Failed persisting encrypted secret: {e}"))?;
    Ok((secret_id, key_version))
}

pub fn decrypt_secret_for_org(
    conn: &Connection,
    org_id: &str,
    secret_id: &str,
    keyring: &KeyRing,
) -> Result<String, String> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT key_version, ciphertext FROM encrypted_secrets WHERE id = ?1 AND org_id = ?2",
            params![secret_id, org_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| format!("Failed loading secret: {e}"))?;

    let (key_version, ciphertext) = row.ok_or_else(|| "Encrypted secret not found".to_string())?;
    keyring.decrypt(&key_version, &ciphertext)
}

pub fn decrypt_instance_secrets(
    conn: &Connection,
    scope: &TenantScope,
    secret_refs: &HashMap<String, String>,
    keyring: &KeyRing,
) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    for (field_name, secret_id) in secret_refs {
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT key_version, ciphertext FROM encrypted_secrets WHERE id = ?1 AND org_id = ?2 AND entity_id = ?3",
                params![secret_id, &scope.org_id, &scope.entity_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("Failed reading secret ref '{field_name}': {e}"))?;
        if let Some((key_version, ciphertext)) = row {
            out.insert(
                field_name.clone(),
                keyring.decrypt(&key_version, &ciphertext)?,
            );
        } else {
            return Err(format!(
                "Secret reference '{secret_id}' for field '{field_name}' missing in tenant scope"
            ));
        }
    }
    Ok(out)
}

pub fn rotate_all_secrets(conn: &Connection, keyring: &KeyRing) -> Result<usize, String> {
    let mut stmt = conn
        .prepare("SELECT id, key_version, ciphertext FROM encrypted_secrets")
        .map_err(|e| format!("Failed preparing secret rotation query: {e}"))?;
    let rows: Vec<(String, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| format!("Failed reading encrypted secrets: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed iterating secrets: {e}"))?;

    let mut rotated = 0usize;
    let now = now_iso();
    for (id, key_version, ciphertext) in rows {
        if key_version == keyring.primary_version() {
            continue;
        }
        let plaintext = keyring.decrypt(&key_version, &ciphertext)?;
        let (new_version, new_cipher) = keyring.encrypt(&plaintext)?;
        conn.execute(
            "UPDATE encrypted_secrets SET key_version = ?1, ciphertext = ?2, rotated_at = ?3, updated_at = ?4 WHERE id = ?5",
            params![&new_version, &new_cipher, &now, &now, &id],
        )
        .map_err(|e| format!("Failed updating rotated secret '{id}': {e}"))?;
        rotated += 1;
    }
    Ok(rotated)
}
