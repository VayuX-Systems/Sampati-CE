use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

pub trait StorageBackend: Send + Sync {
    fn put(&self, key: &str, data: &[u8]) -> Result<String, String>;
    fn get(&self, key: &str) -> Result<Vec<u8>, String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

#[derive(Debug, Clone)]
pub struct LocalFilesystemStorage {
    root: PathBuf,
}

impl LocalFilesystemStorage {
    pub fn new(root: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&root).map_err(|e| {
            format!(
                "Failed creating storage directory '{}': {e}",
                root.display()
            )
        })?;
        let canonical = std::fs::canonicalize(&root)
            .map_err(|e| format!("Failed resolving storage directory: {e}"))?;
        Ok(Self { root: canonical })
    }

    fn resolve_safe_path(&self, key: &str) -> Result<PathBuf, String> {
        let rel = Path::new(key);
        if rel.is_absolute() || key.trim().is_empty() {
            return Err("Invalid storage key".to_string());
        }
        let mut clean = PathBuf::new();
        for comp in rel.components() {
            match comp {
                Component::Normal(part) => clean.push(part),
                Component::CurDir => {}
                _ => return Err("Path traversal is forbidden in storage keys".to_string()),
            }
        }
        if clean.as_os_str().is_empty() {
            return Err("Empty storage key".to_string());
        }
        let full = self.root.join(clean);
        if !full.starts_with(&self.root) {
            return Err("Storage path escaped root boundary".to_string());
        }
        Ok(full)
    }
}

impl StorageBackend for LocalFilesystemStorage {
    fn put(&self, key: &str, data: &[u8]) -> Result<String, String> {
        let path = self.resolve_safe_path(key)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating blob directory: {e}"))?;
        }
        std::fs::write(&path, data).map_err(|e| format!("Failed writing evidence blob: {e}"))?;
        let mut hasher = Sha256::new();
        hasher.update(data);
        Ok(hex::encode(hasher.finalize()))
    }

    fn get(&self, key: &str) -> Result<Vec<u8>, String> {
        let path = self.resolve_safe_path(key)?;
        std::fs::read(&path).map_err(|e| format!("Failed reading evidence blob: {e}"))
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        let path = self.resolve_safe_path(key)?;
        if path.exists() {
            std::fs::remove_file(&path)
                .map_err(|e| format!("Failed deleting evidence blob: {e}"))?;
        }
        Ok(())
    }
}

pub fn sanitize_filename(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("evidence.bin");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned.chars().all(|c| c == '.') {
        "evidence.bin".to_string()
    } else {
        cleaned.chars().take(180).collect()
    }
}
