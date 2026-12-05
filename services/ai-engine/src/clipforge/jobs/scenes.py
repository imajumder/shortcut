"""Scene detection and representative-frame sampling.

PySceneDetect decodes the video once with a content detector. Afterwards one
frame per scene is sampled at its midpoint with OpenCV and written as a JPEG.

The thumbnail directory is resolved by the Rust core and passed in; the engine
only writes fixed `scene-NNNN.jpg` names inside it, never a path derived from
user text.
"""

from __future__ import annotations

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


def detect(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
    path = _require_file(params, "path")
    thumbnail_dir = _require_directory(params, "thumbnailDir")
    threshold = _threshold(params)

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

    scenes: list[dict[str, Any]] = []
    for index, (start, end) in enumerate(scene_list):
        start_ms = int(round(start.seconds * 1000))
        end_ms = int(round(end.seconds * 1000))
        if end_ms <= start_ms:
            continue
        scenes.append({"startMs": start_ms, "endMs": end_ms, "thumbnail": None})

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

    capture = cv2.VideoCapture(str(path))
    if not capture.isOpened():
        capture.release()
        raise JobError("The video could not be reopened for frame sampling.")

    sampled = 0
    try:
        for index in range(limit):
            ctx.check_cancelled()
            scene = scenes[index]
            midpoint = (scene["startMs"] + scene["endMs"]) // 2
            # VideoCapture positions in milliseconds; OpenCV seeks to the
            # nearest decodable frame, which is sufficient for a preview.
            capture.set(cv2.CAP_PROP_POS_MSEC, float(midpoint))
            ok, frame = capture.read()
            if not ok or frame is None:
                continue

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
