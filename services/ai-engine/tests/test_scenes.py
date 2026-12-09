"""Tests for scene detection and frame sampling helpers."""

from __future__ import annotations

import threading
from pathlib import Path
from typing import Any

import pytest

from clipforge.jobs import JobCancelled, JobContext, JobError
from clipforge.jobs import scenes
from clipforge.jobs.scenes import THUMBNAIL_NAME, regroup, thumbnail_name


def test_regroup_respects_the_clip_length_limits() -> None:
    # Three 2 s scenes become one 6 s scene when 5 s is the minimum.
    assert regroup([(0, 2_000), (2_000, 4_000), (4_000, 6_000)], 5_000, 60_000) == [
        (0, 6_000)
    ]

    # A 12 s scene splits into pieces no longer than 5 s, without losing time.
    pieces = regroup([(0, 12_000)], 2_000, 5_000)
    assert len(pieces) == 3
    assert pieces[0][0] == 0
    assert pieces[-1][1] == 12_000
    assert all(end - start <= 5_000 for start, end in pieces)

    # A short tail joins its neighbour instead of staying a sliver.
    assert regroup([(0, 6_000), (6_000, 7_000)], 5_000, 60_000) == [(0, 7_000)]

    assert regroup([], 5_000, 60_000) == []


def emit_noop(event: str, job_id: str, data: dict[str, Any]) -> None:
    pass


def test_subject_detector_finds_the_active_side_of_a_frame() -> None:
    """OpenCV 5 has no Haar cascade, so the activity fallback must work."""
    import cv2  # noqa: PLC0415
    import numpy as np  # noqa: PLC0415

    from clipforge.jobs.focus import detect_subject  # noqa: PLC0415

    frame = np.zeros((120, 320, 3), dtype=np.uint8)
    for x in range(210, 320, 4):
        frame[:, x] = 255

    center, confidence, label = detect_subject(cv2, np, frame)
    assert center > 0.55, "the busy right half should win"
    assert 0.0 <= confidence <= 1.0
    assert label in {"action", "static"}

    # A uniform frame has no subject: the honest answer is the middle, zero
    # confidence, static.
    blank = np.zeros((120, 320, 3), dtype=np.uint8)
    center, confidence, label = detect_subject(cv2, np, blank)
    assert center == 0.5
    assert confidence == 0.0
    assert label == "static"


def context(cancel: threading.Event | None = None) -> JobContext:
    return JobContext(
        job_id="job-s",
        job_type="detect_scenes",
        _emit=emit_noop,
        _cancel=cancel or threading.Event(),
    )


def test_thumbnail_names_are_fixed_width_and_validated() -> None:
    assert thumbnail_name(0) == "scene-0000.jpg"
    assert thumbnail_name(41) == "scene-0041.jpg"
    assert THUMBNAIL_NAME.match(thumbnail_name(9999))
    # Anything outside the fixed pattern is rejected by the writer.
    assert not THUMBNAIL_NAME.match("../scene-0001.jpg")
    assert not THUMBNAIL_NAME.match("scene-1.jpg")
    assert not THUMBNAIL_NAME.match("scene-0001.png")


def test_rejects_missing_or_relative_inputs(tmp_path: Path) -> None:
    with pytest.raises(JobError, match="did not receive path"):
        scenes.detect(context(), {"thumbnailDir": str(tmp_path)})

    with pytest.raises(JobError, match="absolute"):
        scenes.detect(
            context(),
            {"path": "relative.mp4", "thumbnailDir": str(tmp_path)},
        )

    with pytest.raises(JobError, match="missing"):
        scenes.detect(
            context(),
            {"path": str(tmp_path / "nope.mp4"), "thumbnailDir": str(tmp_path)},
        )


def test_rejects_invalid_threshold(tmp_path: Path) -> None:
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"\x00" * 16)
    for bad in (0, -5, 101, "high"):
        with pytest.raises(JobError, match="threshold"):
            scenes.detect(
                context(),
                {
                    "path": str(source),
                    "thumbnailDir": str(tmp_path / "thumbs"),
                    "threshold": bad,
                },
            )


def _write_video(path: Path, frames: int = 30, fps: int = 10) -> None:
    import cv2  # noqa: PLC0415 - test helper
    import numpy as np  # noqa: PLC0415

    writer = cv2.VideoWriter(
        str(path), cv2.VideoWriter_fourcc(*"mp4v"), fps, (160, 120)
    )
    assert writer.isOpened()
    for index in range(frames):
        frame = np.full((120, 160, 3), index * 4 % 255, dtype=np.uint8)
        writer.write(frame)
    writer.release()


def test_samples_a_thumbnail_per_scene(tmp_path: Path) -> None:
    source = tmp_path / "clip.mp4"
    _write_video(source, frames=30, fps=10)
    thumbs = tmp_path / "thumbs"
    thumbs.mkdir()

    scenes_list = [
        {"startMs": 0, "endMs": 1000, "thumbnail": None},
        {"startMs": 1000, "endMs": 2000, "thumbnail": None},
    ]
    progress: list[float] = []

    def emit(event: str, job_id: str, data: dict[str, Any]) -> None:
        if event == "job.progress":
            progress.append(data["progress"])

    ctx = JobContext(
        job_id="job-s",
        job_type="detect_scenes",
        _emit=emit,
        _cancel=threading.Event(),
    )

    sampled = scenes._sample_frames(ctx, source, thumbs, scenes_list, limit=2)

    assert sampled == 2
    assert scenes_list[0]["thumbnail"] == "scene-0000.jpg"
    assert scenes_list[1]["thumbnail"] == "scene-0001.jpg"
    for scene in scenes_list:
        target = thumbs / scene["thumbnail"]
        assert target.is_file()
        assert target.read_bytes()[:2] == b"\xff\xd8", "thumbnail must be a JPEG"
    # No temporary files survive.
    assert not [entry for entry in thumbs.iterdir() if entry.name.endswith(".tmp.jpg")]
    assert progress == sorted(progress)
    assert progress[-1] <= 1.0


def test_cancel_stops_sampling_between_scenes(tmp_path: Path) -> None:
    """The sampling pass checks cancellation between scenes."""
    source = tmp_path / "clip.mp4"
    _write_video(source, frames=30, fps=10)
    thumbs = tmp_path / "thumbs"
    thumbs.mkdir()

    cancel = threading.Event()

    def emit(event: str, job_id: str, data: dict[str, Any]) -> None:
        if event == "job.progress":
            cancel.set()

    fake_scenes = [
        {"startMs": 0, "endMs": 1000, "thumbnail": None},
        {"startMs": 1000, "endMs": 2000, "thumbnail": None},
        {"startMs": 2000, "endMs": 3000, "thumbnail": None},
    ]

    with pytest.raises(JobCancelled):
        scenes._sample_frames(
            JobContext(
                job_id="job-s",
                job_type="detect_scenes",
                _emit=emit,
                _cancel=cancel,
            ),
            source,
            thumbs,
            fake_scenes,
            limit=len(fake_scenes),
        )

    assert fake_scenes[1]["thumbnail"] is None
    assert fake_scenes[2]["thumbnail"] is None
