# SPDX-License-Identifier: MIT
"""A small, honest HTTP helper for live collection.

Standard library only, so a plugin has no dependency to install and no
transitive supply chain.  It is deliberately thin: TLS verification is always
on, redirects are not followed (a compliance tool should not be quietly sent
somewhere else), and the response body is capped.

Most plugins will use `requests` or a vendor SDK instead.  This exists so that
live collection works on a machine with nothing installed, and so the audit
trail of what a plugin sent is easy to read in one place.
"""

from __future__ import annotations

import json
import ssl
import urllib.error
import urllib.parse
import urllib.request

from .protocol import ERROR_AUTH, ERROR_RUNTIME, PluginFailure

DEFAULT_TIMEOUT = 20
MAX_BYTES = 8_000_000
USER_AGENT = "sampati-plugin/0.1 (+https://vayux.systems/sampati)"


class FetchError(PluginFailure):
    pass


def fetch(url: str, *, method: str = "GET", headers=None, params=None,
          json_body=None, timeout: int = DEFAULT_TIMEOUT) -> dict:
    """GET or POST and return decoded JSON.

    Raises FetchError with kind `auth` for 401/403 so the dashboard can point at
    the credential rather than the code.
    """
    if params:
        sep = "&" if "?" in url else "?"
        url = url + sep + urllib.parse.urlencode(params)

    body = None
    sent = dict(headers or {})
    sent.setdefault("User-Agent", USER_AGENT)
    sent.setdefault("Accept", "application/json")
    if json_body is not None:
        body = json.dumps(json_body).encode()
        sent.setdefault("Content-Type", "application/json")

    request = urllib.request.Request(url, data=body, headers=sent, method=method.upper())
    context = ssl.create_default_context()

    try:
        with urllib.request.urlopen(request, timeout=timeout, context=context) as response:
            payload = response.read(MAX_BYTES + 1)
            if len(payload) > MAX_BYTES:
                raise FetchError(
                    f"response from {url} exceeds {MAX_BYTES} bytes", ERROR_RUNTIME
                )
            status = getattr(response, "status", 200)
    except urllib.error.HTTPError as exc:
        kind = ERROR_AUTH if exc.code in (401, 403, 407) else ERROR_RUNTIME
        raise FetchError(
            f"{url} returned HTTP {exc.code}", kind, _sniff(exc)
        ) from exc
    except urllib.error.URLError as exc:
        raise FetchError(
            f"could not reach {url}: {exc.reason}",
            ERROR_RUNTIME,
            "check the network and the base URL for this plugin",
        ) from exc
    except TimeoutError as exc:
        raise FetchError(f"{url} timed out after {timeout}s", ERROR_RUNTIME) from exc

    if status >= 400:
        raise FetchError(f"{url} returned HTTP {status}", ERROR_RUNTIME)

    if not payload.strip():
        return {}
    try:
        return json.loads(payload.decode("utf-8", "replace"))
    except json.JSONDecodeError as exc:
        raise FetchError(
            f"{url} did not return JSON", ERROR_RUNTIME, payload[:400].decode("utf-8", "replace")
        ) from exc


def _sniff(exc) -> str:
    try:
        return exc.read(600).decode("utf-8", "replace")
    except Exception:  # noqa: BLE001
        return ""


def paginate(url: str, *, items_key: str, cursor_key: str = "next_token",
             cursor_param: str = "marker", limit: int = 50, **kwargs) -> list:
    """Follow a token-style pagination loop and return every item.

    Bounded by `limit` calls so a bug in a platform's cursor cannot make the
    plugin spin until the dashboard kills it.
    """
    out: list = []
    params = dict(kwargs.pop("params", None) or {})
    for _ in range(limit):
        page = fetch(url, params=params, **kwargs)
        rows = page.get(items_key)
        if rows is None:
            break
        out.extend(rows)
        cursor = page.get(cursor_key)
        if not cursor:
            break
        params[cursor_param] = cursor
    return out
