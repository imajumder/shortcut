"""Scene detection and representative-frame sampling.

PySceneDetect decodes the video once with a content detector. Afterwards one
frame per scene is sampled at its midpoint with OpenCV and written as a JPEG.

The thumbnail directory is resolved by the Rust core and passed in; the engine
only writes fixed `scene-NNNN.jpg` names inside it, never a path derived from
user text.
"""

from __future__ import annotations

import math
import re
from pathlib import Path
from typing import Any

from clipforge.jobs import JobCancelled, JobContext, JobError

# A scene list is for navigation; unbounded thumbnail extraction on a 3-hour
# recording would be slow and fill the disk. All scenes are stored, but only
# this many get a sampled frame.
MAX_THUMBNAILS = 200
THUMBNAIL_NAME = re.compile(r"^scene-\d{4}\.jpg$")
THUMBNAIL_WIDTH = 320


def thumbnail_name(index: int) -> str:
    return f"scene-{index:04d}.jpg"


def _require_file(params: dict[str, Any], key: str) -> Path:
    raw = params.get(key)
    if not isinstance(raw, str) or not raw:
        raise JobError(f"The job did not receive {key}.")
    path = Path(raw)
    if not path.is_absolute():
        raise JobError(f"{key} must be an absolute path.")
    if not path.is_file():
        raise JobError(f"The media file is missing: {path}")
    return path


def _require_directory(params: dict[str, Any], key: str) -> Path:
    raw = params.get(key)
    if not isinstance(raw, str) or not raw:
        raise JobError(f"The job did not receive {key}.")
    path = Path(raw)
    if not path.is_absolute():
        raise JobError(f"{key} must be an absolute path.")
    try:
        path.mkdir(parents=True, exist_ok=True)
    except OSError as error:
        raise JobError(f"The thumbnail folder could not be created: {error}") from error
    return path


def _threshold(params: dict[str, Any]) -> float:
    value = params.get("threshold", 27.0)
    if not isinstance(value, (int, float)) or not 1.0 <= float(value) <= 100.0:
        raise JobError("threshold must be a number between 1 and 100.")
    return float(value)


def _limits(params: dict[str, Any]) -> tuple[int, int]:
    """Shortest and longest scene, from the user's clip length settings."""
    raw_min = params.get("minMs", 5_000)
    raw_max = params.get("maxMs", 60_000)
    if not isinstance(raw_min, int) or not isinstance(raw_max, int):
        raise JobError("minMs and maxMs must be integers.")
    if raw_min < 1_000 or raw_max > 600_000 or raw_min >= raw_max:
        raise JobError("The clip length limits are invalid.")
    return raw_min, raw_max


def regroup(
    ranges: list[tuple[int, int]], min_ms: int, max_ms: int
) -> list[tuple[int, int]]:
    """Merge scenes shorter than min and split scenes longer than max.

    The covered span never changes: only the boundaries between scenes move, so
    no part of the video is lost or invented.
    """
    if not ranges:
        return []
    min_ms = max(1, min_ms)
    max_ms = max(min_ms + 1, max_ms)

    merged: list[tuple[int, int]] = []
    current_start, current_end = ranges[0]
    for start, end in ranges[1:]:
        if current_end - current_start < min_ms:
            current_end = max(current_end, end)
        else:
            merged.append((current_start, current_end))
            current_start, current_end = start, end
    merged.append((current_start, current_end))

    # A short tail joins its neighbour instead of becoming a 1-second scene.
    if len(merged) > 1 and merged[-1][1] - merged[-1][0] < min_ms:
        last = merged.pop()
        previous = merged.pop()
        merged.append((previous[0], last[1]))

    result: list[tuple[int, int]] = []
    for start, end in merged:
        length = end - start
        if length <= max_ms:
            result.append((start, end))
            continue
        parts = math.ceil(length / max_ms)
        # Fewer, longer parts when splitting would create slivers.
        while parts > 1 and length / parts < min_ms:
            parts -= 1
        step = length / parts
        for index in range(parts):
            piece_start = int(round(start + index * step))
            piece_end = end if index == parts - 1 else int(round(start + (index + 1) * step))
            if piece_end > piece_start:
                result.append((piece_start, piece_end))
    return result


def detect(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
    path = _require_file(params, "path")
    thumbnail_dir = _require_directory(params, "thumbnailDir")
    threshold = _threshold(params)
    min_ms, max_ms = _limits(params)

    try:
        from scenedetect import ContentDetector, SceneManager, open_video  # noqa: PLC0415
    except ImportError as error:
        raise JobError("Scene detection is unavailable: PySceneDetect is not installed.") from error

    try:
        video = open_video(str(path))
    except Exception as error:  # noqa: BLE001 - OpenCV raises many types
        raise JobError(f"The video could not be opened for scene detection: {error}") from error

    total_frames = int(video.duration.frame_num) if video.duration else 0
    manager = SceneManager()
    manager.add_detector(ContentDetector(threshold=threshold))

    def on_frame(_image: Any, timecode: Any) -> None:
        if ctx._cancel.is_set():
            # detect_scenes has no stop flag in 0.7; unwinding is the documented
            # way to abort mid-pass.
            raise JobCancelled()
        if total_frames > 0:
            ctx.progress(
                0.5 * min(1.0, timecode.frame_num / total_frames), "detecting scenes"
            )

    try:
        manager.detect_scenes(video=video, callback=on_frame, show_progress=False)
        scene_list = manager.get_scene_list(start_in_scene=True)
    except JobCancelled:
        raise
    except Exception as error:  # noqa: BLE001 - decoder raises many types
        raise JobError(f"Scene detection failed: {error}") from error
    finally:
        try:
            video.close()
        except Exception:  # noqa: BLE001 - closing must never mask the real error
            pass

    ctx.check_cancelled()
    ctx.progress(0.5, "sampling frames")

    raw_ranges: list[tuple[int, int]] = []
    for start, end in scene_list:
        start_ms = int(round(start.seconds * 1000))
        end_ms = int(round(end.seconds * 1000))
        if end_ms > start_ms:
            raw_ranges.append((start_ms, end_ms))

    # Respect the user's clip length limits before anything is stored.
    scenes: list[dict[str, Any]] = [
        {
            "startMs": start,
            "endMs": end,
            "thumbnail": None,
            "filmstrip": None,
            "subjectX": 0.5,
            "faceConfidence": 0.0,
            "label": "static",
        }
        for start, end in regroup(raw_ranges, min_ms, max_ms)
    ]

    sampled = _sample_frames(
        ctx, path, thumbnail_dir, scenes, limit=min(len(scenes), MAX_THUMBNAILS)
    )

    ctx.progress(1.0, "done")
    return {
        "detector": "content",
        "threshold": threshold,
        "scenes": scenes,
        "sampledFrames": sampled,
        "truncatedFrames": max(0, len(scenes) - sampled),
    }


# Fractions of a scene that are inspected for the subject. Three is enough to
# catch a person who enters or leaves, without decoding the whole scene.
SAMPLE_FRACTIONS = (0.25, 0.5, 0.75)


def _sample_frames(
    ctx: JobContext,
    path: Path,
    thumbnail_dir: Path,
    scenes: list[dict[str, Any]],
    *,
    limit: int,
) -> int:
    if limit == 0:
        return 0

    ctx.check_cancelled()

    import cv2  # noqa: PLC0415 - optional dependency
    import numpy as np  # noqa: PLC0415

    from clipforge.jobs.focus import detect_subject  # noqa: PLC0415

    capture = cv2.VideoCapture(str(path))
    if not capture.isOpened():
        capture.release()
        raise JobError("The video could not be reopened for frame sampling.")

    sampled = 0
    try:
        for index in range(limit):
            ctx.check_cancelled()
            scene = scenes[index]
            start, end = scene["startMs"], scene["endMs"]
            span = max(1, end - start)

            best: tuple[float, Any, float, float, str] | None = None
            fallback_frame: Any = None
            strip: list[Any] = []

            for fraction in SAMPLE_FRACTIONS:
                position = start + int(span * fraction)
                # VideoCapture positions in milliseconds; OpenCV seeks to the
                # nearest decodable frame, which is sufficient for a preview.
                capture.set(cv2.CAP_PROP_POS_MSEC, float(position))
                ok, frame = capture.read()
                if not ok or frame is None:
                    continue
                if fallback_frame is None:
                    fallback_frame = frame

                # One small frame per sample, for the filmstrip below.
                strip.append(
                    cv2.resize(frame, (160, 90), interpolation=cv2.INTER_AREA)
                )

                center, confidence, label = detect_subject(cv2, np, frame)
                # A confident, centered subject is the best frame to show.
                score = confidence * 0.7 + (1.0 - abs(center - 0.5) * 2.0) * 0.3
                if best is None or score > best[0]:
                    best = (score, frame, center, confidence, label)

            if fallback_frame is None:
                continue

            if best is not None:
                _score, frame, subject_x, confidence, label = best
                scene["subjectX"] = round(subject_x, 4)
                scene["faceConfidence"] = round(confidence, 4)
                scene["label"] = label
            else:
                frame = fallback_frame
                scene["subjectX"] = 0.5
                scene["faceConfidence"] = 0.0
                scene["label"] = "static"

            height, width = frame.shape[:2]
            if width > THUMBNAIL_WIDTH:
                scale = THUMBNAIL_WIDTH / width
                frame = cv2.resize(
                    frame,
                    (THUMBNAIL_WIDTH, max(1, int(round(height * scale)))),
                    interpolation=cv2.INTER_AREA,
                )

            name = thumbnail_name(index)
            target = thumbnail_dir / name
            if not THUMBNAIL_NAME.match(name) or target.parent != thumbnail_dir:
                raise JobError("Refusing to write an unexpected thumbnail path.")

            temp = thumbnail_dir / f".{name}.tmp.jpg"
            if not cv2.imwrite(str(temp), frame, [int(cv2.IMWRITE_JPEG_QUALITY), 82]):
                raise JobError("A scene thumbnail could not be encoded.")
            temp.replace(target)
            scene["thumbnail"] = name

            # A single strip image (three frames side by side) is cheaper than
            # three more files and makes the scene recognisable at a glance.
            if len(strip) >= 2:
                strip_name = f"scene-{index:04d}-strip.jpg"
                strip_temp = thumbnail_dir / f".{strip_name}.tmp.jpg"
                if cv2.imwrite(
                    str(strip_temp), np.hstack(strip), [int(cv2.IMWRITE_JPEG_QUALITY), 80]
                ):
                    strip_temp.replace(thumbnail_dir / strip_name)
                    scene["filmstrip"] = strip_name

            sampled += 1

            ctx.progress(0.5 + 0.5 * ((index + 1) / limit), "sampling frames")
    finally:
        capture.release()

    return sampled


def register(manager: Any) -> None:
    manager.register("detect_scenes", detect, prepare=_prepare)


def _prepare() -> None:
    """Import native libraries on the protocol thread (see JobDefinition.prepare)."""
    try:
        import cv2  # noqa: F401, PLC0415
        import scenedetect  # noqa: F401, PLC0415
    except ImportError as error:
        raise JobError(
            f"Scene detection is unavailable: {error}"
        ) from error
