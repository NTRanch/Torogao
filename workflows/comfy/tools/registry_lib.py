"""Shared helpers for the torogao ComfyUI workflow registry.

Canonicalisation (C1 section 6.1, registry form `json-sort-keys-compact-utf8-v1`):
a graph's canonical bytes are its JSON value serialised with sorted keys,
compact separators, UTF-8, no trailing newline. The registered copy stored
in the tree is exactly those bytes; the graph's identity is their SHA-256.
"""
import hashlib
import json

CANONICALISATION = "json-sort-keys-compact-utf8-v1"


def canonical_bytes(obj) -> bytes:
    return json.dumps(
        obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 22), b""):
            h.update(chunk)
    return h.hexdigest()


def load_graph(path):
    """Return (parsed, raw_bytes) for a graph JSON file."""
    with open(path, "rb") as fh:
        raw = fh.read()
    return json.loads(raw.decode("utf-8")), raw
