"""Speech transcription job.

The Rust core extracts a canonical mono 16 kHz PCM WAV with FFmpeg and passes
its path plus an installed faster-whisper model directory. Audio is decoded by
the standard library and handed to faster-whisper as a float32 array, so the
result never depends on PyAV's container demuxer.

Progress is the end timestamp of the last emitted segment divided by the audio
duration: real work completed, not an estimate.
"""

from __future__ import annotations

import logging
import math
import os
import wave
from pathlib import Path
from typing import Any, Iterable

from clipforge.jobs import JobCancelled, JobContext, JobError

logger = logging.getLogger(__name__)

SAMPLE_RATE = 16_000
SAMPLE_WIDTH = 2
CHANNELS = 1


def _is_vad_asset_error(error: Exception) -> bool:
    """True when faster-whisper could not load its bundled Silero VAD model.

    A frozen sidecar can miss the ONNX asset. Falling back to a VAD-less pass
    keeps transcription working instead of failing the whole job, and the
    warning makes the packaging defect visible in the log.
    """
    message = f"{type(error).__name__}: {error}".lower()
    return "silero" in message or ("onnx" in message and "no_suchfile" in message)


def read_wav(path: Path) -> tuple[Any, float]:
    """Read a canonical mono 16 kHz PCM WAV into float32 samples."""
    try:
        import numpy as np  # noqa: PLC0415 - optional dependency
    except ImportError as error:  # pragma: no cover - depends on install
        raise JobError("numpy is not installed in the AI engine.") from error

    with wave.open(str(path), "rb") as handle:
        if (
            handle.getnchannels() != CHANNELS
            or handle.getframerate() != SAMPLE_RATE
            or handle.getsampwidth() != SAMPLE_WIDTH
        ):
            raise JobError(
                "The extracted audio is not mono 16 kHz 16-bit PCM. Re-run the import."
            )
        frames = handle.getnframes()
        raw = handle.readframes(frames)
    samples = np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0
    duration = frames / SAMPLE_RATE if SAMPLE_RATE else 0.0
    return samples, duration


def _load_model(model_path: str, device: str = "cpu") -> Any:
    """Import and load faster-whisper lazily.

    Kept as a module function so tests can substitute a fake model without the
    real package or weights. `device` is validated by the caller and is either
    "cpu" or "cuda"; CUDA falls back to the CPU when the runtime is missing so a
    GPU request never turns into a failed job.
    """
    try:
        from faster_whisper import WhisperModel  # noqa: PLC0415 - heavy optional import
    except ImportError as error:
        raise JobError(
            "Speech recognition is unavailable: faster-whisper is not installed."
        ) from error

    if device == "cuda":
        try:
            return WhisperModel(model_path, device="cuda", compute_type="float16")
        except Exception:  # noqa: BLE001 - fall back to the CPU below
            pass

    try:
        return WhisperModel(model_path, device="cpu", compute_type="int8")
    except Exception as error:  # noqa: BLE001 - CTranslate2 raises many types
        raise JobError(f"The speech model could not be loaded: {error}") from error


def _require_path(params: dict[str, Any], key: str, *, directory: bool) -> Path:
    raw = params.get(key)
    if not isinstance(raw, str) or not raw:
        raise JobError(f"The job did not receive {key}.")
    path = Path(raw)
    if not path.is_absolute():
        raise JobError(f"{key} must be an absolute path.")
    if directory:
        if not path.is_dir():
            raise JobError(f"The speech model folder is missing: {path}")
    elif not path.is_file():
        raise JobError(f"The audio file is missing: {path}")
    return path


def _segment_record(segment: Any) -> dict[str, Any]:
    text = str(getattr(segment, "text", "")).strip()
    confidence = None
    average = getattr(segment, "avg_logprob", None)
    if isinstance(average, (int, float)) and math.isfinite(average):
        # exp(avg log probability) in [0, 1]. This is a model score, not a
        # calibrated probability; the UI labels it as confidence.
        confidence = round(min(1.0, max(0.0, math.exp(float(average)))), 4)

    # Real word timings feed the styled captions. Only words the model
    # actually timed are kept - nothing is interpolated here.
    words: list[dict[str, Any]] = []
    for word in getattr(segment, "words", None) or []:
        start = getattr(word, "start", None)
        end = getattr(word, "end", None)
        token = str(getattr(word, "word", "")).strip()
        if (
            isinstance(start, (int, float))
            and isinstance(end, (int, float))
            and end > start
            and token
        ):
            words.append(
                {
                    "startMs": int(round(float(start) * 1000)),
                    "endMs": int(round(float(end) * 1000)),
                    "text": token,
                }
            )

    return {
        "startMs": int(round(float(segment.start) * 1000)),
        "endMs": int(round(float(segment.end) * 1000)),
        "text": text,
        "confidence": confidence,
        "words": words,
    }


def transcribe(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
    audio_path = _require_path(params, "audioPath", directory=False)
    model_path = _require_path(params, "modelPath", directory=True)
    language = params.get("language")
    if language is not None and not isinstance(language, str):
        raise JobError("language must be a string when provided.")
    device = params.get("device", "cpu")
    if device not in ("cpu", "cuda"):
        raise JobError("device must be 'cpu' or 'cuda'.")

    ctx.progress(0.02, "loading model")
    model = _load_model(str(model_path), device)
    ctx.check_cancelled()

    samples, decoded_duration = read_wav(audio_path)
    ctx.progress(0.05, "transcribing")

    try:
        segments, info = model.transcribe(
            samples,
            beam_size=1,
            vad_filter=True,
            word_timestamps=True,
            language=language or None,
        )
        total = float(getattr(info, "duration", 0.0) or decoded_duration or 0.0)
        records = _collect(ctx, segments, total)
    except (JobError, JobCancelled):
        raise
    except Exception as error:  # noqa: BLE001 - model runtimes raise many types
        if not _is_vad_asset_error(error):
            raise JobError(f"Transcription failed: {error}") from error
        logger.warning("Silero VAD is unavailable (%s); retrying without it.", error)
        try:
            segments, info = model.transcribe(
                samples,
                beam_size=1,
                vad_filter=False,
                word_timestamps=True,
                language=language or None,
            )
            total = float(getattr(info, "duration", 0.0) or decoded_duration or 0.0)
            records = _collect(ctx, segments, total)
        except (JobError, JobCancelled):
            raise
        except Exception as retry_error:  # noqa: BLE001 - model runtimes raise many types
            raise JobError(f"Transcription failed: {retry_error}") from retry_error

    ctx.progress(1.0, "done")
    return {
        "language": getattr(info, "language", None),
        "languageProbability": round(
            float(getattr(info, "language_probability", 0.0) or 0.0), 4
        ),
        "durationMs": int(round(total * 1000)),
        "modelName": model_path.name,
        # False means the model heard no speech (music, SFX, silence). The
        # pipeline keeps going with scene and audio analysis.
        "speechDetected": bool(records),
        "text": " ".join(record["text"] for record in records if record["text"]),
        "segments": records,
    }


def _collect(
    ctx: JobContext, segments: Iterable[Any], total: float
) -> list[dict[str, Any]]:
    records: list[dict[str, Any]] = []
    for segment in segments:
        ctx.check_cancelled()
        record = _segment_record(segment)
        if record["text"]:
            records.append(record)
        if total > 0:
            ctx.progress(min(0.99, float(segment.end) / total), "transcribing")
    return records


def _prepare() -> None:
    """Import native ML libraries on the protocol thread.

    A worker importing them while the main thread is blocked on stdin can
    deadlock on Windows (verified with numpy). See JobDefinition.prepare.
    """
    try:
        import faster_whisper  # noqa: F401, PLC0415 - deliberate pre-import
        import numpy  # noqa: F401, PLC0415
        import onnxruntime  # noqa: F401, PLC0415 - Silero VAD runtime
    except ImportError as error:
        raise JobError(f"Speech recognition is unavailable: {error}") from error


def register(manager: Any) -> None:
    manager.register("transcribe", transcribe, prepare=_prepare)
