"""Pluggable evidence blob storage (LocalFilesystemStorage for CE; S3/GCS pluggable later)."""

from __future__ import annotations

import hashlib
import re
import uuid
from abc import ABC, abstractmethod
from dataclasses import dataclass
from pathlib import Path

ALLOWED_UPLOAD_EXTENSIONS = frozenset(
    {"pdf", "md", "txt", "docx", "png", "jpg", "jpeg", "csv", "json"}
)
SAFE_ID_RE = re.compile(r"^[A-Za-z0-9_-]{1,64}$")

EXTENSION_MIME_MAP: dict[str, str] = {
    "pdf": "application/pdf",
    "md": "text/markdown",
    "txt": "text/plain",
    "docx": "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "png": "image/png",
    "jpg": "image/jpeg",
    "jpeg": "image/jpeg",
    "csv": "text/csv",
    "json": "application/json",
}


class StorageError(ValueError):
    """Raised when an upload violates safety limits or a blob path is invalid."""


@dataclass(frozen=True)
class StoredObject:
    storage_key: str
    content_hash: str
    size_bytes: int
    file_type: str
    mime_type: str
    original_filename: str


class StorageBackend(ABC):
    """Abstract blob store interface for manual evidence documents."""

    @abstractmethod
    async def put_object(
        self,
        *,
        org_id: str,
        entity_id: str,
        filename: str,
        data: bytes,
        max_bytes: int,
    ) -> StoredObject:
        """Persist bytes safely under a tenant-scoped key and return checksum metadata."""

    @abstractmethod
    async def get_object(self, storage_key: str) -> bytes:
        """Read bytes for a previously stored object key."""


def _sanitize_filename(filename: str) -> tuple[str, str]:
    clean = Path(filename).name.strip()
    if not clean or "." not in clean:
        raise StorageError("Uploaded file must include a valid filename and extension.")
    ext = clean.rsplit(".", 1)[-1].lower()
    if ext not in ALLOWED_UPLOAD_EXTENSIONS:
        allowed = ", ".join(sorted(ALLOWED_UPLOAD_EXTENSIONS))
        raise StorageError(f"File type '.{ext}' is not allowed. Allowed: {allowed}")
    # Keep printable basename bounded
    safe_name = re.sub(r"[^A-Za-z0-9._ -]", "_", clean)[:200]
    return safe_name, ext


class LocalFilesystemStorage(StorageBackend):
    """Tenant-namespaced local disk blob storage with strict path-traversal protection."""

    def __init__(self, root_dir: str | Path) -> None:
        self._root = Path(root_dir).resolve()

    def _resolve_safe(self, storage_key: str) -> Path:
        candidate = (self._root / storage_key).resolve()
        try:
            candidate.relative_to(self._root)
        except ValueError as exc:
            raise StorageError("Invalid storage key path.") from exc
        return candidate

    async def put_object(
        self,
        *,
        org_id: str,
        entity_id: str,
        filename: str,
        data: bytes,
        max_bytes: int,
    ) -> StoredObject:
        if not SAFE_ID_RE.match(org_id) or not SAFE_ID_RE.match(entity_id):
            raise StorageError("Invalid tenant identifier for storage path.")
        if not data:
            raise StorageError("Uploaded file is empty.")
        if len(data) > max_bytes:
            raise StorageError(f"File exceeds maximum allowed size ({max_bytes} bytes).")

        safe_name, ext = _sanitize_filename(filename)
        digest = hashlib.sha256(data).hexdigest()
        storage_key = f"{org_id}/{entity_id}/{uuid.uuid4().hex}.{ext}"
        target = self._resolve_safe(storage_key)
        target.parent.mkdir(parents=True, exist_ok=True)
        # Write exclusively so blobs are immutable once written
        with target.open("xb") as handle:
            handle.write(data)
        return StoredObject(
            storage_key=storage_key,
            content_hash=digest,
            size_bytes=len(data),
            file_type=ext,
            mime_type=EXTENSION_MIME_MAP.get(ext, "application/octet-stream"),
            original_filename=safe_name,
        )

    async def get_object(self, storage_key: str) -> bytes:
        target = self._resolve_safe(storage_key)
        if not target.is_file():
            raise FileNotFoundError(f"Stored object not found: {storage_key}")
        return target.read_bytes()
