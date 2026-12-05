"""Environment and package capability detection.

Imports are probed with ``importlib.util.find_spec`` so a missing optional
package degrades into an honest capability report instead of crashing the
engine at startup.
"""

from __future__ import annotations

import importlib.util
import os
import platform
from functools import lru_cache
from typing import Any

# Import name -> human-readable package name.
OPTIONAL_PACKAGES: dict[str, str] = {
    "faster_whisper": "faster-whisper",
    "ctranslate2": "ctranslate2",
    "silero_vad": "silero-vad",
    "scenedetect": "PySceneDetect",
    "cv2": "opencv-python-headless",
    "librosa": "librosa",
    "sentence_transformers": "sentence-transformers",
    "av": "PyAV",
    "numpy": "numpy",
    "pydantic": "pydantic",
}


def _module_available(module_name: str) -> bool:
    try:
        return importlib.util.find_spec(module_name) is not None
    except (ImportError, ValueError):
        return False


def _cuda_available() -> bool:
    """Ask CTranslate2 directly; never infer CUDA from a vendor name."""
    try:
        import ctranslate2  # noqa: PLC0415 - optional dependency

        return int(ctranslate2.get_cuda_device_count()) > 0
    except Exception:  # pragma: no cover - depends on host hardware
        return False


@lru_cache(maxsize=1)
def collect_capabilities() -> dict[str, Any]:
    packages = {
        display_name: _module_available(module_name)
        for module_name, display_name in OPTIONAL_PACKAGES.items()
    }

    notes: list[str] = []
    if not packages.get("faster-whisper"):
        notes.append(
            "Speech transcription is unavailable until the AI package set is installed."
        )
    if not packages.get("scenedetect"):
        notes.append("Scene detection is unavailable until PySceneDetect is installed.")
    if not _cuda_available():
        notes.append(
            "No CUDA device detected. The required processing pipeline uses CPU."
        )

    return {
        "pythonVersion": platform.python_version(),
        "platform": platform.platform(aliased=True),
        "cpuCount": os.cpu_count() or 0,
        "cudaAvailable": _cuda_available(),
        "packages": packages,
        "notes": notes,
    }
