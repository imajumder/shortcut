"""Tests for explainable highlight detection (no model required)."""

from __future__ import annotations

import threading
import wave
from pathlib import Path
from typing import Any

import pytest

from clipforge.jobs import JobContext, JobError
from clipforge.jobs import highlights
from clipforge.jobs.highlights import (
    WEIGHTS,
    _lexical,
    _speech_score,
    build_windows,
    detect,
    parse_duration,
    parse_scenes,
    parse_segments,
    parse_weights,
)


def test_parse_window_limits_uses_settings_and_rejects_reversed_ranges() -> None:
    from clipforge.jobs.highlights import parse_window_limits

    assert parse_window_limits({}) == (4_000, 60_000, 32_000)
    assert parse_window_limits({"minWindowMs": 8_000, "maxWindowMs": 20_000}) == (
        8_000,
        20_000,
        14_000,
    )
    for bad in (
        {"minWindowMs": 20_000, "maxWindowMs": 8_000},
        {"minWindowMs": 500, "maxWindowMs": 20_000},
        {"minWindowMs": "short", "maxWindowMs": 20_000},
        {"minWindowMs": 8_000, "maxWindowMs": 700_000},
    ):
        with pytest.raises(JobError):
            parse_window_limits(bad)


def test_parse_weights_normalises_and_rejects_garbage() -> None:
    assert parse_weights(None) == WEIGHTS

    tuned = parse_weights({"speech": 2, "audio": 1, "unknown": 5})
    assert tuned == {"speech": 2 / 3, "audio": 1 / 3}

    for bad in ({"speech": 0}, {"speech": "fast"}, {"unknown": 1}):
        with pytest.raises(JobError):
            parse_weights(bad)



def write_wav(path: Path, seconds: float = 60.0, amplitude: int = 8_000) -> None:
    with wave.open(str(path), "wb") as handle:
        handle.setnchannels(1)
        handle.setsampwidth(2)
        handle.setframerate(16_000)
        frame = amplitude.to_bytes(2, "little", signed=True)
        handle.writeframes(frame * int(16_000 * seconds))


def context(events: list[dict[str, Any]] | None = None) -> JobContext:
    def emit(event: str, job_id: str, data: dict[str, Any]) -> None:
        if events is not None and event == "job.progress":
            events.append(data)

    return JobContext(
        job_id="job-h",
        job_type="detect_highlights",
        _emit=emit,
        _cancel=threading.Event(),
    )


TRANSCRIPT = [
    {"startMs": 0, "endMs": 3_000, "text": "Welcome to the show."},
    {"startMs": 3_000, "endMs": 8_000, "text": "Today we explain how to edit faster."},
    {"startMs": 8_500, "endMs": 13_000, "text": "Why does this matter? Because time is money."},
    {"startMs": 40_000, "endMs": 46_000, "text": "Here is the important part: three steps!"},
    {"startMs": 46_000, "endMs": 52_000, "text": "Try it and share your result."},
]


def params(audio: Path, **extra: Any) -> dict[str, Any]:
    return {"audioPath": str(audio), "transcript": TRANSCRIPT, **extra}


def test_windows_break_on_pauses_and_scene_cuts() -> None:
    segments = parse_segments(TRANSCRIPT)
    windows = build_windows(segments, [])

    # The 27 s gap between 13 s and 40 s must split the transcript.
    assert windows == [(0, 13_000), (40_000, 52_000)]

    # A scene cut inside the first window splits it too.
    split = build_windows(segments, [(6_000, 8_000)])
    assert split[0] == (0, 8_000)
    assert split[1][0] == 8_500


def test_invalid_transcript_and_scenes_are_rejected() -> None:
    # A transcript is optional: an absent or empty one is not an error.
    assert parse_segments(None) == []
    assert parse_segments([]) == []
    assert parse_segments([{"startMs": 0, "endMs": 10, "text": "   "}]) == []
    with pytest.raises(JobError, match="must be a list"):
        parse_segments("not a transcript")
    with pytest.raises(JobError, match="invalid segment"):
        parse_segments([{"startMs": 10, "endMs": 5, "text": "backwards"}])
    with pytest.raises(JobError, match="invalid range"):
        parse_scenes([{"startMs": 100, "endMs": 100}])
    with pytest.raises(JobError, match="durationMs"):
        parse_duration(-5)


def test_audio_only_runs_need_a_duration_or_scenes(tmp_path: Path) -> None:
    audio = tmp_path / "audio.wav"
    write_wav(audio)

    # No transcript, no scenes, no duration: nothing can be measured.
    with pytest.raises(JobError, match="scene detection or transcription"):
        detect(context([]), {"audioPath": str(audio)})

    # With a duration the file is scored on a fixed grid using audio only.
    result = detect(
        context([]),
        {"audioPath": str(audio), "transcript": [], "durationMs": 12_000},
    )
    assert result["windowsScored"] > 0
    assert result["sceneCount"] == 0
    for candidate in result["candidates"]:
        assert candidate["scores"]["availableSignals"] == ["audio"]
        assert "speech" in candidate["scores"]["missingSignals"]
        assert candidate["transcriptExcerpt"] == ""

    # Scenes alone also produce measurable windows.
    with_scenes = detect(
        context([]),
        {
            "audioPath": str(audio),
            "scenes": [{"startMs": 0, "endMs": 4_000}, {"startMs": 4_000, "endMs": 9_000}],
        },
    )
    assert with_scenes["sceneCount"] == 2
    assert with_scenes["windowsScored"] >= 2


def test_lexical_and_speech_scores_are_bounded() -> None:
    question, notes = _lexical("Why does this matter? Really!")
    assert 0.0 <= question <= 1.0
    assert "asks a question" in notes

    assert _speech_score(155) == pytest.approx(1.0)
    assert 0.0 <= _speech_score(0) <= 1.0
    assert 0.0 <= _speech_score(400) <= 1.0
    assert _speech_score(155) > _speech_score(30)


def test_detect_scores_available_signals_and_explains_them(tmp_path: Path) -> None:
    audio = tmp_path / "audio.wav"
    write_wav(audio)
    progress: list[dict[str, Any]] = []

    result = detect(context(progress), params(audio))

    assert result["sceneCount"] == 0
    assert result["candidates"], "expected at least one candidate"
    available = result["candidates"][0]["scores"]["availableSignals"]
    assert available == ["audio", "lexical", "speech"]
    assert result["candidates"][0]["scores"]["missingSignals"] == ["visual"]

    for candidate in result["candidates"]:
        assert candidate["endMs"] > candidate["startMs"]
        assert 0.0 <= candidate["confidence"] <= 1.0
        components = candidate["scores"]["components"]
        assert {component["signal"] for component in components} == set(available)
        assert sum(component["weight"] for component in components) == pytest.approx(1.0, abs=1e-3)
        assert sum(component["points"] for component in components) == pytest.approx(
            candidate["confidence"], abs=1e-3
        )
        assert candidate["reason"].endswith(".")

    confidences = [candidate["confidence"] for candidate in result["candidates"]]
    assert confidences == sorted(confidences, reverse=True)
    assert [candidate["rank"] for candidate in result["candidates"]] == list(
        range(1, len(result["candidates"]) + 1)
    )

    progress_values = [entry["progress"] for entry in progress]
    assert progress_values == sorted(progress_values)
    assert progress_values[-1] == 1.0


def test_scenes_add_the_visual_signal(tmp_path: Path) -> None:
    audio = tmp_path / "audio.wav"
    write_wav(audio)

    result = detect(
        context(),
        params(audio, scenes=[{"startMs": 1_000, "endMs": 7_000}, {"startMs": 9_000, "endMs": 12_000}]),
    )

    candidate = result["candidates"][0]
    signals = {component["signal"] for component in candidate["scores"]["components"]}
    assert "visual" in signals
    assert candidate["scores"]["missingSignals"] == []
    assert "scene cut" in candidate["reason"]


def test_detection_is_deterministic(tmp_path: Path) -> None:
    audio = tmp_path / "audio.wav"
    write_wav(audio)
    first = detect(context(), params(audio))
    second = detect(context(), params(audio))
    assert first == second


def test_rejects_missing_audio_and_bad_limits(tmp_path: Path) -> None:
    with pytest.raises(JobError, match="audioPath"):
        detect(context(), {"transcript": TRANSCRIPT})

    audio = tmp_path / "audio.wav"
    write_wav(audio)
    with pytest.raises(JobError, match="maxCandidates"):
        detect(context(), params(audio, maxCandidates=0))
    with pytest.raises(JobError, match="maxCandidates"):
        detect(context(), params(audio, maxCandidates=101))

    with pytest.raises(JobError, match="missing"):
        detect(context(), {"audioPath": str(tmp_path / "nope.wav"), "transcript": TRANSCRIPT})


def test_limits_the_number_of_candidates(tmp_path: Path) -> None:
    audio = tmp_path / "audio.wav"
    write_wav(audio)
    result = detect(context(), params(audio, maxCandidates=1))
    assert len(result["candidates"]) == 1
    assert result["windowsScored"] >= 1
