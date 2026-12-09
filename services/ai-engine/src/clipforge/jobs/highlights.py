"""Explainable highlight detection.

Candidates are windows of consecutive transcript segments. Each window is
scored from signals that genuinely exist for the file:

- speech:   words per minute of the window text
- audio:    RMS loudness of the window, relative to the rest of the file
- lexical:  questions, exclamations, numbers and emphasis phrases
- visual:   scene cuts per minute inside the window (only if scenes exist)

Every component records its raw measurement, its normalised value and the
points it contributed, so the UI can explain a score instead of showing a
mystery number. Missing signals are excluded and the remaining weights are
renormalised; they are never replaced with a guess.
"""

from __future__ import annotations

import math
import re
from dataclasses import dataclass
from typing import Any

from clipforge.jobs import JobContext, JobError
from clipforge.jobs.transcription import read_wav

MIN_WINDOW_MS = 4_000
MAX_WINDOW_MS = 60_000
TARGET_WINDOW_MS = 30_000
PAUSE_BREAK_MS = 1_200
PAD_MS = 250
MAX_WINDOWS = 4_000
DEFAULT_MAX_CANDIDATES = 10
MAX_CANDIDATES = 100

WEIGHTS = {
    "speech": 0.35,
    "audio": 0.30,
    "lexical": 0.20,
    "visual": 0.15,
}

EMPHASIS_PHRASES = (
    "how to",
    "because",
    "the key",
    "important",
    "secret",
    "best",
    "mistake",
    "actually",
    "remember",
    "never",
    "always",
    "biggest",
    "step",
    "result",
)

_WORD = re.compile(r"[A-Za-z0-9']+")


@dataclass
class _Segment:
    start_ms: int
    end_ms: int
    text: str


def _clamp(value: float, low: float = 0.0, high: float = 1.0) -> float:
    return max(low, min(high, value))


def parse_segments(raw: Any) -> list[_Segment]:
    """Return the transcript segments, or an empty list when there is none.

    A transcript is optional: without one the job still scores audio energy and
    scene cuts, and the missing signals are excluded rather than guessed.
    """
    if raw is None:
        return []
    if not isinstance(raw, list):
        raise JobError("transcript must be a list of segments.")

    segments: list[_Segment] = []
    for item in raw:
        if not isinstance(item, dict):
            raise JobError("The transcript contains an invalid segment.")
        start = item.get("startMs")
        end = item.get("endMs")
        text = item.get("text")
        if (
            not isinstance(start, int)
            or not isinstance(end, int)
            or end <= start
            or start < 0
            or not isinstance(text, str)
        ):
            raise JobError("The transcript contains an invalid segment.")
        if text.strip():
            segments.append(_Segment(start_ms=start, end_ms=end, text=text.strip()))

    segments.sort(key=lambda segment: (segment.start_ms, segment.end_ms))
    return segments


def parse_duration(raw: Any) -> int:
    if raw is None:
        return 0
    if not isinstance(raw, int) or raw < 0:
        raise JobError("durationMs must be a non-negative integer.")
    return raw


def parse_weights(raw: Any) -> dict[str, float]:
    """Signal weights, optionally adjusted by user feedback.

    The Rust core sends the project's tuned weights. They are validated and
    renormalised here; an unknown signal is ignored and a bad value is an
    error, never silently replaced.
    """
    if raw is None:
        return dict(WEIGHTS)
    if not isinstance(raw, dict):
        raise JobError("weights must be an object.")

    parsed: dict[str, float] = {}
    for name, value in raw.items():
        if name not in WEIGHTS:
            continue
        if not isinstance(value, (int, float)) or not math.isfinite(float(value)):
            raise JobError("weights must be finite numbers.")
        if float(value) <= 0:
            raise JobError("weights must be positive.")
        parsed[name] = float(value)
    if not parsed:
        raise JobError("weights must contain at least one known signal.")
    total = sum(parsed.values())
    return {name: value / total for name, value in parsed.items()}


def parse_scenes(raw: Any) -> list[tuple[int, int]]:
    if raw is None:
        return []
    if not isinstance(raw, list):
        raise JobError("Scene data must be a list.")
    scenes: list[tuple[int, int]] = []
    for item in raw:
        if not isinstance(item, dict):
            raise JobError("The scene data contains an invalid entry.")
        start, end = item.get("startMs"), item.get("endMs")
        if not isinstance(start, int) or not isinstance(end, int) or end <= start or start < 0:
            raise JobError("The scene data contains an invalid range.")
        scenes.append((start, end))
    scenes.sort()
    return scenes


def parse_window_limits(params: dict[str, Any]) -> tuple[int, int, int]:
    """Clip length limits from Settings, plus the target (their midpoint)."""
    raw_min = params.get("minWindowMs", MIN_WINDOW_MS)
    raw_max = params.get("maxWindowMs", MAX_WINDOW_MS)
    if not isinstance(raw_min, int) or not isinstance(raw_max, int):
        raise JobError("minWindowMs and maxWindowMs must be integers.")
    if raw_min < 1_000 or raw_max > 600_000 or raw_min >= raw_max:
        raise JobError("The clip length limits are invalid.")
    return raw_min, raw_max, (raw_min + raw_max) // 2


def build_windows(
    segments: list[_Segment],
    scenes: list[tuple[int, int]],
    min_ms: int = MIN_WINDOW_MS,
    max_ms: int = MAX_WINDOW_MS,
    target_ms: int = TARGET_WINDOW_MS,
) -> list[tuple[int, int]]:
    """Group segments into windows that break on pauses, scene cuts and length."""
    scene_starts = [start for start, _ in scenes]
    windows: list[tuple[int, int]] = []
    current_start: int | None = None
    current_end: int | None = None
    previous: _Segment | None = None

    def flush() -> None:
        nonlocal current_start, current_end
        if current_start is not None and current_end is not None:
            windows.append((current_start, current_end))
        current_start = None
        current_end = None

    for segment in segments:
        if len(windows) >= MAX_WINDOWS:
            break
        if current_start is None:
            current_start, current_end = segment.start_ms, segment.end_ms
            previous = segment
            continue

        assert current_end is not None and previous is not None
        gap = segment.start_ms - current_end
        length = current_end - current_start
        scene_cut = any(current_start < start < segment.start_ms for start in scene_starts)
        too_long = segment.end_ms - current_start > max_ms
        long_enough = length >= target_ms

        if gap > PAUSE_BREAK_MS or scene_cut or too_long or (long_enough and gap > 0):
            flush()
            current_start, current_end = segment.start_ms, segment.end_ms
        else:
            current_end = max(current_end, segment.end_ms)
        previous = segment

    flush()
    return [
        (start, end)
        for start, end in windows
        if end - start >= min_ms or len(windows) == 1
    ]


def fallback_windows(
    scenes: list[tuple[int, int]],
    duration_ms: int,
    min_ms: int = MIN_WINDOW_MS,
    max_ms: int = MAX_WINDOW_MS,
    target_ms: int = TARGET_WINDOW_MS,
) -> list[tuple[int, int]]:
    """Windows for audio-only files: scene boundaries, or a fixed grid.

    Used when no transcript exists. Each window is still a real, measurable
    slice of the file, so every score stays explainable.
    """
    spans: list[tuple[int, int]] = []
    if scenes:
        for start, end in scenes:
            if duration_ms and start >= duration_ms:
                break
            stop = min(end, duration_ms) if duration_ms else end
            if stop > start:
                spans.append((start, stop))
    if not spans and duration_ms > 0:
        step = target_ms
        cursor = 0
        while cursor < duration_ms and len(spans) < MAX_WINDOWS:
            spans.append((cursor, min(cursor + step, duration_ms)))
            cursor += step

    windows: list[tuple[int, int]] = []
    for start, end in spans:
        while end - start > max_ms and len(windows) < MAX_WINDOWS:
            windows.append((start, start + target_ms))
            start += target_ms
        if end - start >= min_ms or (not windows and end > start):
            windows.append((start, end))
    return windows[:MAX_WINDOWS]


def _clock(ms: int) -> str:
    total = max(0, ms) // 1000
    return f"{total // 3600}:{(total % 3600) // 60:02d}:{total % 60:02d}" if total >= 3600 else f"{total // 60}:{total % 60:02d}"


def _window_text(segments: list[_Segment], start: int, end: int) -> str:
    parts = [
        segment.text
        for segment in segments
        if segment.end_ms > start and segment.start_ms < end
    ]
    return " ".join(parts).strip()


def audio_rms(samples: Any, start_ms: int, end_ms: int, rate: int = 16_000) -> float:
    import numpy as np  # noqa: PLC0415 - optional dependency

    first = max(0, int(start_ms * rate / 1000))
    last = min(len(samples), int(end_ms * rate / 1000))
    if last <= first:
        return 0.0
    chunk = samples[first:last]
    if chunk.size == 0:
        return 0.0
    return float(np.sqrt(np.mean(np.square(chunk))))


def _speech_score(wpm: float) -> float:
    # Comfortable explanatory speech is roughly 130-180 wpm.
    return _clamp(1.0 - abs(wpm - 155.0) / 155.0)


def _lexical(text: str) -> tuple[float, list[str]]:
    notes: list[str] = []
    score = 0.0

    if "?" in text:
        score += 0.35
        notes.append("asks a question")
    exclamations = text.count("!")
    if exclamations:
        score += min(0.2, 0.1 * exclamations)
        notes.append("emphatic tone")
    numbers = sum(1 for token in _WORD.findall(text) if any(c.isdigit() for c in token))
    if numbers:
        score += min(0.15, 0.05 * numbers)
        notes.append("mentions specifics")
    lowered = text.lower()
    hits = [phrase for phrase in EMPHASIS_PHRASES if phrase in lowered]
    if hits:
        score += min(0.3, 0.1 * len(hits))
        notes.append("uses emphasis wording")

    return _clamp(score), notes


def _title(text: str) -> str:
    cleaned = " ".join(text.split())
    first = re.split(r"(?<=[.!?])\s", cleaned, maxsplit=1)[0]
    if len(first) > 70:
        first = first[:67].rstrip() + "…"
    return first or "Untitled segment"


def _summary(text: str) -> str:
    cleaned = " ".join(text.split())
    return cleaned if len(cleaned) <= 240 else cleaned[:237].rstrip() + "…"


def _category(question: bool, audio: float, visual: float) -> str:
    if question:
        return "question"
    if audio >= 0.7:
        return "high-energy"
    if visual >= 0.6:
        return "visual-change"
    return "explanation"


def detect(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
    segments = parse_segments(params.get("transcript"))
    scenes = parse_scenes(params.get("scenes"))
    duration_ms = parse_duration(params.get("durationMs"))
    weights = parse_weights(params.get("weights"))
    min_ms, max_ms, target_ms = parse_window_limits(params)

    raw_audio = params.get("audioPath")
    if not isinstance(raw_audio, str) or not raw_audio:
        raise JobError("The job did not receive audioPath.")
    from pathlib import Path  # noqa: PLC0415

    audio_path = Path(raw_audio)
    if not audio_path.is_absolute() or not audio_path.is_file():
        raise JobError("The extracted audio file is missing.")

    max_candidates = params.get("maxCandidates", DEFAULT_MAX_CANDIDATES)
    if not isinstance(max_candidates, int) or not 1 <= max_candidates <= MAX_CANDIDATES:
        raise JobError(f"maxCandidates must be an integer between 1 and {MAX_CANDIDATES}.")

    ctx.progress(0.05, "reading audio")
    samples, _ = read_wav(audio_path)

    ctx.progress(0.15, "segmenting")
    if segments:
        windows = build_windows(segments, scenes, min_ms, max_ms, target_ms)
    else:
        windows = fallback_windows(scenes, duration_ms, min_ms, max_ms, target_ms)
    if not windows:
        raise JobError(
            "No highlight windows could be built. Run scene detection or transcription first."
        )

    rms_values = [audio_rms(samples, start, end) for start, end in windows]
    reference = _percentile(rms_values, 0.9) or max(rms_values) or 1.0

    scene_starts = [start for start, _ in scenes]
    candidates: list[dict[str, Any]] = []

    for index, (start, end) in enumerate(windows):
        ctx.check_cancelled()
        text = _window_text(segments, start, end)
        # With a transcript, silent gaps between segments are not highlights.
        # Without one, every window is scored on the signals that exist.
        if segments and not text:
            continue

        window_ms = end - start
        minutes = max(window_ms / 60_000.0, 1e-6)
        words = len(_WORD.findall(text))
        wpm = words / minutes

        audio = _clamp(rms_values[index] / reference) if reference > 0 else 0.0
        cuts = sum(1 for scene_start in scene_starts if start <= scene_start < end)
        visual = _clamp(cuts / minutes / 12.0) if scenes else 0.0

        available = {"audio": audio}
        notes: list[str] = []
        if text:
            available["speech"] = _speech_score(wpm)
            lexical, notes = _lexical(text)
            available["lexical"] = lexical
        if scenes:
            available["visual"] = visual

        total_weight = sum(weights[name] for name in available)
        components = []
        points_total = 0.0
        for name, value in available.items():
            weight = weights[name] / total_weight
            points = weight * value
            points_total += points
            components.append(
                {
                    "signal": name,
                    "normalized": round(value, 4),
                    "weight": round(weight, 4),
                    "points": round(points, 4),
                }
            )

        confidence = round(_clamp(points_total), 4)
        question = "?" in text
        if text:
            title = _title(text)
            summary = _summary(text)
        else:
            title = _clock(start) + " – " + _clock(end)
            summary = (
                "No speech in this segment; scored on audio energy"
                + (" and scene changes." if scenes else ".")
            )
        candidates.append(
            {
                "startMs": start,
                "endMs": end,
                "title": title,
                "summary": summary,
                "category": _category(question, audio, visual),
                "transcriptExcerpt": _summary(text) if text else "",
                "confidence": confidence,
                "reason": _reason(wpm if text else None, audio, cuts, notes, bool(scenes)),
                "scores": {
                    "components": components,
                    "availableSignals": sorted(available),
                    "missingSignals": sorted(set(weights) - set(available)),
                },
            }
        )
        ctx.progress(0.15 + 0.8 * ((index + 1) / len(windows)), "scoring")

    if not candidates:
        raise JobError("No highlights could be scored from this file.")

    candidates.sort(key=lambda item: (-item["confidence"], item["startMs"]))
    selected = candidates[:max_candidates]
    for rank, candidate in enumerate(selected, start=1):
        candidate["rank"] = rank

    ctx.progress(1.0, "done")
    return {
        "candidates": selected,
        "windowsScored": len(candidates),
        "sceneCount": len(scenes),
        "weights": weights,
    }


def _reason(
    wpm: float | None, audio: float, cuts: int, notes: list[str], has_scenes: bool
) -> str:
    parts = (
        [f"Speech at {round(wpm)} words per minute"]
        if wpm is not None
        else ["No speech in this window"]
    )
    if audio >= 0.6:
        parts.append("above-average audio energy")
    elif audio <= 0.2:
        parts.append("quiet audio")
    if has_scenes:
        parts.append(f"{cuts} scene cut{'s' if cuts != 1 else ''}")
    parts.extend(notes)
    return "; ".join(parts) + "."


def _percentile(values: list[float], fraction: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, int(math.floor(fraction * (len(ordered) - 1)))))
    return ordered[index]


def register(manager: Any) -> None:
    manager.register("detect_highlights", detect, prepare=_prepare)


def _prepare() -> None:
    """Import native libraries on the protocol thread (see JobDefinition.prepare)."""
    try:
        import numpy  # noqa: F401, PLC0415
    except ImportError as error:
        raise JobError(f"Highlight detection is unavailable: {error}") from error
