"""Tests for the speech transcription job (no model required)."""

from __future__ import annotations

import threading
import wave
from pathlib import Path
from typing import Any

import pytest

from clipforge.jobs import JobCancelled, JobContext, JobError
from clipforge.jobs import transcription
from clipforge.jobs.transcription import read_wav, transcribe


class FakeSegment:
    def __init__(self, start: float, end: float, text: str, avg_logprob: float = -0.2) -> None:
        self.start = start
        self.end = end
        self.text = text
        self.avg_logprob = avg_logprob


class FakeInfo:
    duration = 6.0
    language = "en"
    language_probability = 0.98


class FakeModel:
    def __init__(self, segments: list[FakeSegment]) -> None:
        self._segments = segments

    def transcribe(self, samples: Any, **kwargs: Any) -> Any:
        assert kwargs["beam_size"] == 1
        return iter(self._segments), FakeInfo()


def write_wav(path: Path, *, rate: int = 16_000, channels: int = 1, seconds: float = 1.0) -> None:
    with wave.open(str(path), "wb") as handle:
        handle.setnchannels(channels)
        handle.setsampwidth(2)
        handle.setframerate(rate)
        handle.writeframes(b"\x00\x00" * int(rate * seconds) * channels)


def collector() -> tuple[list[tuple[str, dict[str, Any]]], Any]:
    events: list[tuple[str, dict[str, Any]]] = []

    def emit(event: str, job_id: str, data: dict[str, Any]) -> None:
        events.append((event, data))

    return events, emit


def context(emit: Any, cancel: threading.Event | None = None) -> JobContext:
    return JobContext(
        job_id="job-t",
        job_type="transcribe",
        _emit=emit,
        _cancel=cancel or threading.Event(),
    )


def test_read_wav_accepts_canonical_audio(tmp_path: Path) -> None:
    source = tmp_path / "audio.wav"
    write_wav(source, seconds=0.5)

    samples, duration = read_wav(source)

    assert len(samples) == 8_000
    assert duration == pytest.approx(0.5)


def test_read_wav_rejects_wrong_format(tmp_path: Path) -> None:
    stereo = tmp_path / "stereo.wav"
    write_wav(stereo, channels=2)
    with pytest.raises(JobError, match="mono 16 kHz"):
        read_wav(stereo)

    wrong_rate = tmp_path / "rate.wav"
    write_wav(wrong_rate, rate=44_100)
    with pytest.raises(JobError, match="mono 16 kHz"):
        read_wav(wrong_rate)


def test_transcribe_returns_real_segments_and_monotonic_progress(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    audio = tmp_path / "audio.wav"
    write_wav(audio, seconds=6.0)
    model_dir = tmp_path / "model"
    model_dir.mkdir()

    monkeypatch.setattr(
        transcription,
        "_load_model",
        lambda _path, device="cpu": FakeModel(
            [
                FakeSegment(0.0, 2.0, " Hello there."),
                FakeSegment(2.0, 6.0, " General Kenobi."),
            ]
        ),
    )

    events, emit = collector()
    result = transcribe(
        context(emit),
        {"audioPath": str(audio), "modelPath": str(model_dir)},
    )

    assert result["language"] == "en"
    assert result["text"] == "Hello there. General Kenobi."
    assert [segment["startMs"] for segment in result["segments"]] == [0, 2000]
    assert [segment["endMs"] for segment in result["segments"]] == [2000, 6000]
    assert result["segments"][0]["confidence"] == pytest.approx(0.8187, abs=1e-3)

    progress = [data["progress"] for name, data in events if name == "job.progress"]
    assert progress == sorted(progress)
    assert progress[-1] == 1.0


def test_transcribe_rejects_missing_inputs(tmp_path: Path) -> None:
    _, emit = collector()
    with pytest.raises(JobError, match="audioPath"):
        transcribe(context(emit), {"modelPath": str(tmp_path), "audioPath": "relative.wav"})

    audio = tmp_path / "audio.wav"
    write_wav(audio)
    with pytest.raises(JobError, match="model folder is missing"):
        transcribe(
            context(emit),
            {"audioPath": str(audio), "modelPath": str(tmp_path / "missing")},
        )


def test_transcribe_retries_without_vad_when_asset_is_missing(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    audio = tmp_path / "audio.wav"
    write_wav(audio, seconds=2.0)
    model_dir = tmp_path / "model"
    model_dir.mkdir()

    class VadlessModel:
        def __init__(self) -> None:
            self.calls: list[bool] = []

        def transcribe(self, samples: Any, **kwargs: Any) -> Any:
            self.calls.append(bool(kwargs["vad_filter"]))
            if kwargs["vad_filter"]:
                raise RuntimeError(
                    "[ONNXRuntimeError] : 3 : NO_SUCHFILE : Load model from "
                    "silero_vad_v6.onnx failed: File doesn't exist"
                )
            return iter([FakeSegment(0.0, 2.0, " hello")]), FakeInfo()

    model = VadlessModel()
    monkeypatch.setattr(transcription, "_load_model", lambda _path, device="cpu": model)

    events, emit = collector()
    result = transcribe(
        context(emit),
        {"audioPath": str(audio), "modelPath": str(model_dir)},
    )

    assert model.calls == [True, False]
    assert result["text"] == "hello"


def test_transcribe_is_cancellable_between_segments(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    audio = tmp_path / "audio.wav"
    write_wav(audio, seconds=6.0)
    model_dir = tmp_path / "model"
    model_dir.mkdir()

    cancel = threading.Event()

    def emit(event: str, job_id: str, data: dict[str, Any]) -> None:
        if event == "job.progress" and data.get("stage") == "transcribing":
            cancel.set()

    monkeypatch.setattr(
        transcription,
        "_load_model",
        lambda _path, device="cpu": FakeModel(
            [
                FakeSegment(0.0, 2.0, " one"),
                FakeSegment(2.0, 4.0, " two"),
                FakeSegment(4.0, 6.0, " three"),
            ]
        ),
    )

    with pytest.raises(JobCancelled):
        transcribe(
            context(emit, cancel),
            {"audioPath": str(audio), "modelPath": str(model_dir)},
        )
