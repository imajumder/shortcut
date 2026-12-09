"""Plan a vertical reframe by locating the subject in each clip segment.

Frames are sampled inside every segment and the largest detected face sets the
horizontal center. When no face is found the frame center is used, so the plan
never invents a subject that is not there. The result is a per-segment center
that the Rust renderer turns into a crop offset.
"""

from __future__ import annotations

from typing import Any

from clipforge.jobs import JobContext, JobError

SAMPLE_STEP_MS = 500
MAX_SAMPLES_PER_SEGMENT = 240


def _smooth(values: list[float], window: int = 3) -> list[float]:
    """Moving average, so a shaky detector produces a steady camera."""
    if len(values) < 3:
        return [round(value, 4) for value in values]
    half = window // 2
    smoothed: list[float] = []
    for index in range(len(values)):
        low = max(0, index - half)
        high = min(len(values), index + half + 1)
        smoothed.append(round(sum(values[low:high]) / (high - low), 4))
    return smoothed


def _parse_segments(raw: Any) -> list[tuple[int, int]]:
    if not isinstance(raw, list) or not raw:
        raise JobError("The job did not receive any clip segments.")
    if len(raw) > 50:
        raise JobError("A clip can have at most 50 segments.")
    segments: list[tuple[int, int]] = []
    for item in raw:
        if not isinstance(item, dict):
            raise JobError("A clip segment is invalid.")
        start, end = item.get("startMs"), item.get("endMs")
        if not isinstance(start, int) or not isinstance(end, int) or end <= start or start < 0:
            raise JobError("A clip segment has an invalid range.")
        segments.append((start, end))
    return segments


def plan(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
    raw_path = params.get("path")
    if not isinstance(raw_path, str) or not raw_path:
        raise JobError("The job did not receive a video path.")
    segments = _parse_segments(params.get("segments"))

    from pathlib import Path  # noqa: PLC0415

    path = Path(raw_path)
    if not path.is_absolute() or not path.is_file():
        raise JobError("The source video is missing.")

    try:
        import cv2  # noqa: PLC0415 - native dependency
    except ImportError as error:
        raise JobError(f"Subject tracking is unavailable: {error}") from error

    capture = cv2.VideoCapture(str(path))
    if not capture.isOpened():
        raise JobError("The video could not be opened for subject tracking.")

    try:
        import numpy as np  # noqa: PLC0415 - native dependency

        from clipforge.jobs.focus import detect_subject  # noqa: PLC0415

        width = int(capture.get(cv2.CAP_PROP_FRAME_WIDTH)) or 1
        height = int(capture.get(cv2.CAP_PROP_FRAME_HEIGHT)) or 1

        results: list[dict[str, Any]] = []
        total = len(segments)
        for index, (start_ms, end_ms) in enumerate(segments):
            ctx.check_cancelled()
            tracked: list[dict[str, Any]] = []
            cursor = start_ms
            samples = 0
            while cursor < end_ms and samples < MAX_SAMPLES_PER_SEGMENT:
                ctx.check_cancelled()
                capture.set(cv2.CAP_PROP_POS_MSEC, cursor / 1000.0)
                ok, frame = capture.read()
                if not ok:
                    break
                center, confidence, _label = detect_subject(cv2, np, frame)
                if confidence > 0:
                    tracked.append({"tMs": cursor, "centerX": center})
                cursor += SAMPLE_STEP_MS
                samples += 1

            # Smooth the path so the crop glides instead of snapping between
            # detections; the average stays as the fallback for short segments.
            smoothed = _smooth([entry["centerX"] for entry in tracked])
            for entry, value in zip(tracked, smoothed):
                entry["centerX"] = value
            center = (
                sum(entry["centerX"] for entry in tracked) / len(tracked)
                if tracked
                else 0.5
            )
            results.append(
                {
                    "startMs": start_ms,
                    "endMs": end_ms,
                    "centerX": round(center, 4),
                    "samples": samples,
                    "faces": len(tracked),
                    "path": tracked,
                }
            )
            ctx.progress((index + 1) / total, "tracking the subject")

        return {
            "segments": results,
            "width": width,
            "height": height,
            "tracked": sum(1 for item in results if item["faces"] > 0),
        }
    finally:
        capture.release()


def register(manager: Any) -> None:
    manager.register("plan_reframe", plan, prepare=_prepare)


def _prepare() -> None:
    """Import native libraries on the protocol thread (see JobDefinition.prepare)."""
    try:
        import cv2  # noqa: F401, PLC0415
    except ImportError as error:
        raise JobError(f"Subject tracking is unavailable: {error}") from error
