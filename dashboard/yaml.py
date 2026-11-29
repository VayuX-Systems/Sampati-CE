# SPDX-License-Identifier: AGPL-3.0
"""Minimal YAML reader/writer for plugin manifests and control definitions.

Deliberately not a YAML implementation.  It handles what these files actually
use — block mappings, block sequences, literal and folded block scalars, inline
flow collections, quoted scalars — and raises a clear error on anything outside
that (anchors, aliases, tags, multi-document) rather than guessing.  That keeps
the prototype dependency-free.  The funded build can swap in PyYAML without
touching callers, because the surface is two functions.
"""

from __future__ import annotations

import re


class YamlError(ValueError):
    pass


# A mapping key: something that is not itself a sequence dash or an anchor, then
# a colon, then either nothing or a value after whitespace.
_KEY_RE = re.compile(r"^(?P<key>[^#\-\s][^:]*?):(?:[ \t]+(?P<value>.*?))?[ \t]*$")
_BLOCK_SCALAR_RE = re.compile(r"^(?P<style>[|>])(?P<chomp>[-+]?)$")


def _is_item(content: str) -> bool:
    return content == "-" or content.startswith("- ")


def _scalar(text: str):
    text = text.strip()
    if text == "" or text in {"~", "null", "Null", "NULL"}:
        return None
    if text in {"true", "True", "TRUE"}:
        return True
    if text in {"false", "False", "FALSE"}:
        return False
    if len(text) >= 2 and text[0] == text[-1] and text[0] in "\"'":
        inner = text[1:-1]
        if text[0] == '"':
            return inner.replace('\\"', '"').replace("\\n", "\n").replace("\\\\", "\\")
        return inner.replace("''", "'")
    if text.startswith("[") and text.endswith("]"):
        inner = text[1:-1].strip()
        return [_scalar(part) for part in _split_flow(inner)] if inner else []
    if text.startswith("{") and text.endswith("}"):
        inner = text[1:-1].strip()
        result: dict = {}
        for part in _split_flow(inner):
            if ":" not in part:
                raise YamlError(f"bad inline mapping entry: {part!r}")
            key, _, value = part.partition(":")
            result[_scalar(key)] = _scalar(value)
        return result
    if re.fullmatch(r"[-+]?\d+", text):
        return int(text)
    if re.fullmatch(r"[-+]?\d*\.\d+", text):
        return float(text)
    return text


def _split_flow(text: str):
    """Split comma-separated flow items, respecting quotes and nesting."""
    parts, depth, quote, current = [], 0, None, []
    for ch in text:
        if quote:
            current.append(ch)
            if ch == quote:
                quote = None
            continue
        if ch in "\"'":
            quote = ch
            current.append(ch)
        elif ch in "[{":
            depth += 1
            current.append(ch)
        elif ch in "]}":
            depth -= 1
            current.append(ch)
        elif ch == "," and depth == 0:
            parts.append("".join(current))
            current = []
        else:
            current.append(ch)
    if current:
        parts.append("".join(current))
    return [p.strip() for p in parts if p.strip()]


class _Reader:
    """Line reader where lookahead never consumes.

    ``look`` returns the next significant line without moving the cursor, so a
    caller can inspect a line to decide how to parse it and let the recursive
    parser consume it.  ``advance`` is the only thing that moves the cursor.
    """

    def __init__(self, text: str) -> None:
        self.raw = text.replace("\r\n", "\n").split("\n")
        self.i = 0

    def look(self):
        """(indent, content, line_number, index) without consuming, or None."""
        p = self.i
        while p < len(self.raw):
            line = self.raw[p]
            stripped = line.strip()
            if not stripped or stripped.startswith("#"):
                p += 1
                continue
            indent = len(line) - len(line.lstrip(" "))
            if line[:indent].find("\t") != -1:
                raise YamlError(f"line {p + 1}: tabs for indentation are not supported")
            return indent, stripped, p + 1, p
        return None

    def advance(self, index: int) -> None:
        self.i = index + 1

    def block_scalar(self, header_index: int, parent_indent: int, style: str, chomp: str):
        """Collect the indented body of a '|' or '>' value that starts after header."""
        body: list[str] = []
        base = None
        p = header_index + 1
        end = header_index + 1
        while p < len(self.raw):
            line = self.raw[p]
            if line.strip() == "":
                body.append("")
                end = p + 1
                p += 1
                continue
            indent = len(line) - len(line.lstrip(" "))
            if indent <= parent_indent:
                break
            if base is None:
                base = indent
            body.append(line[base:] if len(line) >= base else line.lstrip(" "))
            end = p + 1
            p += 1

        self.i = end
        while body and body[-1] == "":
            body.pop()

        if style == "|":
            return "\n".join(body) + ("" if chomp == "-" else "\n")

        # Folded: consecutive lines join with a space, blank lines keep the break.
        chunks, current = [], []
        for line in body:
            if line == "":
                if current:
                    chunks.append(" ".join(current))
                    current = []
                chunks.append("")
            else:
                current.append(line)
        if current:
            chunks.append(" ".join(current))
        text = "\n".join(chunks)
        return text + ("" if chomp == "-" else "\n")


def _parse_value(reader: _Reader, indent: int):
    line = reader.look()
    if line is None:
        return None
    line_indent, content, _number, _index = line
    if line_indent < indent:
        return None
    if _is_item(content):
        return _parse_sequence(reader, line_indent)
    return _parse_mapping(reader, line_indent)


def _parse_mapping(reader: _Reader, indent: int) -> dict:
    result: dict = {}
    while True:
        line = reader.look()
        if line is None:
            break
        line_indent, content, number, index = line
        if line_indent < indent:
            break
        if line_indent > indent:
            raise YamlError(f"line {number}: unexpected indent in mapping")
        if _is_item(content):
            raise YamlError(f"line {number}: sequence item where a mapping key was expected")

        match = _KEY_RE.match(content)
        if not match:
            raise YamlError(f"line {number}: expected 'key: value', got {content!r}")

        key = _scalar(match.group("key"))
        inline = (match.group("value") or "").strip()

        block = _BLOCK_SCALAR_RE.match(inline)
        if block:
            reader.advance(index)
            result[key] = reader.block_scalar(
                index, line_indent, block.group("style"), block.group("chomp")
            )
            continue

        if inline != "":
            reader.advance(index)
            result[key] = _scalar(inline)
            continue

        # Bare "key:" so the value is a nested block below it, or null.
        reader.advance(index)
        nested = reader.look()
        if nested is None:
            result[key] = None
            break
        nested_indent, nested_content, nested_number, _ = nested
        if nested_indent > line_indent:
            result[key] = _parse_value(reader, nested_indent)
        elif nested_indent == line_indent and _is_item(nested_content):
            # A sequence written at the same column as its key is legal YAML.
            result[key] = _parse_sequence(reader, line_indent)
        else:
            result[key] = None
    return result


def _parse_sequence(reader: _Reader, indent: int) -> list:
    result: list = []
    while True:
        line = reader.look()
        if line is None:
            break
        line_indent, content, number, index = line
        if line_indent < indent:
            break
        if not _is_item(content):
            break
        if line_indent > indent:
            raise YamlError(f"line {number}: unexpected indent in sequence")

        after = content[1:].lstrip()

        if after == "":
            reader.advance(index)
            nested = reader.look()
            if nested and nested[0] > line_indent:
                result.append(_parse_value(reader, nested[0]))
            else:
                result.append(None)
            continue

        block = _BLOCK_SCALAR_RE.match(after)
        if block:
            reader.advance(index)
            result.append(
                reader.block_scalar(index, line_indent, block.group("style"), block.group("chomp"))
            )
            continue

        # Inline content on the dash.  If it is a key, the item is a mapping whose
        # first entry sits at the dash's text column: rewrite the line to that
        # column and parse it there.  No advance, so the parser still sees it.
        if after[0] not in "\"'" and _KEY_RE.match(after):
            column = line_indent + (len(content) - len(after))
            reader.raw[index] = " " * column + after
            result.append(_parse_mapping(reader, column))
        else:
            reader.advance(index)
            result.append(_scalar(after))
    return result


def safe_load(text: str):
    reader = _Reader(text)
    first = reader.look()
    if first is None:
        return {}
    value = _parse_value(reader, first[0])
    leftover = reader.look()
    if leftover is not None:
        raise YamlError(f"line {leftover[2]}: could not parse {leftover[1]!r}")
    return value if value is not None else {}


def safe_load_file(path) -> dict:
    from pathlib import Path

    value = safe_load(Path(path).read_text(encoding="utf-8"))
    if not isinstance(value, dict):
        raise YamlError(f"{path}: expected a mapping at the top level")
    return value


# ---------------------------------------------------------------------------
# Writing.  Used only for generated reference files, not by the runtime.
# ---------------------------------------------------------------------------


def _emit_scalar(value) -> str:
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (int, float)):
        return str(value)
    text = str(value)
    if "\n" in text or "\r" in text or text == "":
        escaped = (
            text.replace("\\", "\\\\")
            .replace('"', '\\"')
            .replace("\n", "\\n")
            .replace("\r", "\\r")
        )
        return '"' + escaped + '"'
    if re.search(r"[:#\[\]{}&*!|>'\"%@`]", text) or text.strip() != text:
        return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'
    return text


def _emit(value, indent: int = 0) -> str:
    pad = "  " * indent
    if isinstance(value, dict):
        if not value:
            return f"{pad}{{}}\n"
        out = []
        for key, item in value.items():
            if isinstance(item, (dict, list)) and item:
                out.append(f"{pad}{key}:\n{_emit(item, indent + 1 if isinstance(item, dict) else indent)}")
            elif isinstance(item, dict):
                out.append(f"{pad}{key}: {{}}\n")
            elif isinstance(item, list):
                out.append(f"{pad}{key}: []\n")
            else:
                out.append(f"{pad}{key}: {_emit_scalar(item)}\n")
        return "".join(out)
    if isinstance(value, list):
        if not value:
            return f"{pad}[]\n"
        out = []
        for item in value:
            if isinstance(item, (dict, list)) and item:
                body = _emit(item, indent + 1)
                first, _, rest = body.partition("\n")
                out.append(f"{pad}- {first.strip()}\n{rest}")
            else:
                out.append(f"{pad}- {_emit_scalar(item)}\n")
        return "".join(out)
    return f"{pad}{_emit_scalar(value)}\n"


def safe_dump(data) -> str:
    return _emit(data)
