"""Streaming content fingerprint.

Reads the file in chunks, hashing as it goes. Progress is the fraction of bytes
actually processed, so the UI shows real movement and cancellation is checked
between chunks. The container format is sniffed from the leading bytes; it is a
hint, not a substitute for FFprobe metadata.
"""

from __future__ import annotations

import hashlib
import os
from pathlib import Path
from typing import Any

from clipforge.jobs import JobContext, JobError

CHUNK_SIZE = 1024 * 1024


def detect_container(head: bytes) -> str:
    """Identify common media containers from their magic bytes."""
    if len(head) >= 12 and head[4:8] == b"ftyp":
        brand = head[8:12].decode("ascii", "replace").strip()
        return f"ISO BMFF ({brand})" if brand else "ISO BMFF"
    if head.startswith(b"\x1aE\xdf\xa3"):
        return "Matroska / WebM"
    if head[:4] == b"RIFF" and head[8:12] == b"WAVE":
        return "WAV"
    if head[:4] == b"RIFF" and head[8:12] == b"AVI ":
        return "AVI"
    if head[:4] == b"fLaC":
        return "FLAC"
    if head[:4] == b"OggS":
        return "Ogg"
    if head[:3] == b"ID3" or (len(head) >= 2 and head[0] == 0xFF and head[1] & 0xE0 == 0xE0):
        return "MPEG audio"
    return "Unknown"


def fingerprint(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
    raw_path = params.get("path")
    if not isinstance(raw_path, str) or not raw_path:
        raise JobError("The job did not receive a file path.")
    path = Path(raw_path)
    if not path.is_absolute():
        raise JobError("The file path must be absolute.")
    if not path.is_file():
        raise JobError("The source file is missing or is not a regular file.")

    total = os.path.getsize(path)
    digest = hashlib.sha256()
    processed = 0
    container = "Unknown"
    ctx.progress(0.0, "hashing")

    with path.open("rb") as handle:
        while True:
            ctx.check_cancelled()
            chunk = handle.read(CHUNK_SIZE)
            if not chunk:
                break
            if processed == 0:
                container = detect_container(chunk[:64])
            digest.update(chunk)
            processed += len(chunk)
            if total > 0:
                ctx.progress(min(1.0, processed / total), "hashing")

    ctx.check_cancelled()
    ctx.progress(1.0, "done")
    return {
        "sha256": digest.hexdigest(),
        "sizeBytes": processed,
        "container": container,
    }


def register(manager: Any) -> None:
    manager.register("media_fingerprint", fingerprint)
