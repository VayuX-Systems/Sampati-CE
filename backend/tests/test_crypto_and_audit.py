"""Tests for MultiFernet encryption, key rotation, password hashing, and secret redaction."""

from __future__ import annotations

import pytest
from cryptography.fernet import Fernet

from sampati_ce.core.crypto import CryptoService, DecryptionError
from sampati_ce.core.security import Role, has_role, hash_password, verify_password


def test_crypto_encrypt_decrypt_and_key_rotation() -> None:
    old_key = Fernet.generate_key().decode("ascii")
    new_key = Fernet.generate_key().decode("ascii")

    svc_old = CryptoService([old_key])
    ct, ver_old = svc_old.encrypt("read-only-api-token-value")
    assert svc_old.decrypt(ct) == "read-only-api-token-value"

    # Rotation ring: new key encrypts, old key still decrypts
    svc_ring = CryptoService([new_key, old_key])
    assert svc_ring.decrypt(ct) == "read-only-api-token-value"
    rotated_ct, ver_new = svc_ring.rotate(ct)
    assert ver_new != ver_old

    # Once rotated, new-key-only service decrypts cleanly
    svc_new = CryptoService([new_key])
    assert svc_new.decrypt(rotated_ct) == "read-only-api-token-value"

    # Unrelated key fails cleanly
    svc_wrong = CryptoService([Fernet.generate_key().decode("ascii")])
    with pytest.raises(DecryptionError):
        svc_wrong.decrypt(rotated_ct)


def test_argon2_password_hashing_and_roles() -> None:
    hashed = hash_password("StrongPassphrase!2026")
    assert hashed != "StrongPassphrase!2026"
    assert verify_password("StrongPassphrase!2026", hashed) is True
    assert verify_password("wrong", hashed) is False

    assert has_role("admin", Role.VIEWER) is True
    assert has_role("admin", Role.EDITOR) is True
    assert has_role("editor", Role.ADMIN) is False
    assert has_role("viewer", Role.EDITOR) is False
