"""Tests for the background job framework and the fingerprint job."""

from __future__ import annotations

import hashlib
import io
import json
import threading
import time
from pathlib import Path
from typing import Any

import pytest

from clipforge.jobs import JobCancelled, JobContext, JobError, JobManager
from clipforge.jobs.fingerprint import detect_container, fingerprint, register
from clipforge.main import FrameWriter
from clipforge.protocol import PROTOCOL_VERSION


class Collector:
    def __init__(self) -> None:
        self._lock = threading.Lock()
        self.events: list[tuple[str, str, dict[str, Any]]] = []
        self._changed = threading.Condition(self._lock)

    def emit(self, event: str, job_id: str, data: dict[str, Any]) -> None:
        with self._changed:
            self.events.append((event, job_id, data))
            self._changed.notify_all()

    def wait_for(self, event: str, job_id: str, timeout: float = 10.0) -> dict[str, Any]:
        deadline = time.monotonic() + timeout
        with self._changed:
            while True:
                for name, jid, data in self.events:
                    if name == event and jid == job_id:
                        return data
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise AssertionError(
                        f"Timed out waiting for {event}; saw {[e[0] for e in self.events]}"
                    )
                self._changed.wait(remaining)

    def names(self, job_id: str) -> list[str]:
        with self._lock:
            return [name for name, jid, _ in self.events if jid == job_id]


def make_manager(collector: Collector, registry: dict[str, Any] | None = None) -> JobManager:
    return JobManager(collector.emit, registry=registry)


def test_fingerprint_reports_real_hash_and_progress(tmp_path: Path) -> None:
    payload = bytes(range(256)) * 4096
    source = tmp_path / "sample.bin"
    source.write_bytes(payload)

    collector = Collector()
    manager = make_manager(collector)
    register(manager)
    try:
        manager.start("job-1", "media_fingerprint", {"path": str(source)})
        completed = collector.wait_for("job.completed", "job-1")
    finally:
        manager.shutdown()

    assert completed["result"]["sha256"] == hashlib.sha256(payload).hexdigest()
    assert completed["result"]["sizeBytes"] == len(payload)
    assert completed["result"]["container"] == "Unknown"

    progress = [
        data["progress"]
        for name, jid, data in collector.events
        if name == "job.progress" and jid == "job-1"
    ]
    assert progress == sorted(progress), "progress must never go backwards"
    assert progress[-1] == 1.0
    assert collector.names("job-1")[0] == "job.started"


def test_fingerprint_rejects_missing_or_relative_paths(tmp_path: Path) -> None:
    collector = Collector()
    manager = make_manager(collector)
    register(manager)
    try:
        manager.start("job-rel", "media_fingerprint", {"path": "relative.mp4"})
        failed = collector.wait_for("job.failed", "job-rel")
        assert "absolute" in failed["message"]

        manager.start(
            "job-missing", "media_fingerprint", {"path": str(tmp_path / "nope.mp4")}
        )
        failed = collector.wait_for("job.failed", "job-missing")
        assert "missing" in failed["message"]
    finally:
        manager.shutdown()


def test_cancel_stops_a_running_job() -> None:
    started = threading.Event()

    def slow(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
        started.set()
        for _ in range(10_000):
            ctx.check_cancelled()
            time.sleep(0.002)
        return {"finished": True}

    collector = Collector()
    manager = make_manager(collector, {"slow": slow})
    try:
        manager.start("job-slow", "slow", {})
        assert started.wait(5), "job did not start"
        assert manager.cancel("job-slow") is True
        collector.wait_for("job.cancelled", "job-slow")
    finally:
        manager.shutdown()

    assert "job.completed" not in collector.names("job-slow")
    # Cancelling an unknown or finished job reports false instead of raising.
    assert manager.cancel("job-slow") is False


def test_rejects_unknown_type_and_duplicate_id() -> None:
    release = threading.Event()

    def blocked(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
        release.wait(5)
        return {}

    collector = Collector()
    manager = make_manager(collector, {"blocked": blocked})
    try:
        with pytest.raises(JobError, match="Unknown job type"):
            manager.start("job-x", "nope", {})

        manager.start("job-dup", "blocked", {})
        with pytest.raises(JobError, match="already running"):
            manager.start("job-dup", "blocked", {})
    finally:
        release.set()
        manager.shutdown()


def test_expected_job_error_becomes_failed_event() -> None:
    def broken(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
        raise JobError("The file could not be read.")

    collector = Collector()
    manager = make_manager(collector, {"broken": broken})
    try:
        manager.start("job-broken", "broken", {})
        failed = collector.wait_for("job.failed", "job-broken")
    finally:
        manager.shutdown()

    assert failed["message"] == "The file could not be read."


def test_frame_writer_serialises_concurrent_events() -> None:
    buffer = io.StringIO()
    writer = FrameWriter(buffer)

    def pump(worker: int) -> None:
        for index in range(100):
            writer.event("job.progress", f"job-{worker}", {"progress": index / 100})

    threads = [threading.Thread(target=pump, args=(worker,)) for worker in range(4)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()

    lines = [line for line in buffer.getvalue().splitlines() if line]
    assert len(lines) == 400
    payloads = [json.loads(line) for line in lines]
    assert all(payload["protocol"] == PROTOCOL_VERSION for payload in payloads)
    assert all(payload["type"] == "event" for payload in payloads)


@pytest.mark.parametrize(
    ("head", "expected"),
    [
        (b"\x00\x00\x00\x18ftypisom....", "ISO BMFF (isom)"),
        (b"\x1aE\xdf\xa3rest", "Matroska / WebM"),
        (b"RIFF\x00\x00\x00\x00WAVEfmt ", "WAV"),
        (b"RIFF\x00\x00\x00\x00AVI LIST", "AVI"),
        (b"fLaC\x00\x00", "FLAC"),
        (b"OggS\x00\x02", "Ogg"),
        (b"ID3\x04\x00", "MPEG audio"),
        (b"\xff\xfb\x90\x00", "MPEG audio"),
        (b"nonsense", "Unknown"),
    ],
)
def test_container_sniffing(head: bytes, expected: str) -> None:
    assert detect_container(head) == expected


def test_prepare_runs_before_the_worker_starts() -> None:
    order: list[str] = []

    def prepare() -> None:
        order.append("prepare")

    def work(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
        order.append("worker")
        return {}

    collector = Collector()
    manager = make_manager(collector, {"ordered": work})
    manager.register("ordered", work, prepare=prepare)
    try:
        manager.start("job-order", "ordered", {})
        collector.wait_for("job.completed", "job-order")
    finally:
        manager.shutdown()

    assert order == ["prepare", "worker"]


def test_a_failing_prepare_rejects_the_job_without_dispatching() -> None:
    ran = False

    def prepare() -> None:
        raise JobError("native libraries are unavailable")

    def work(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
        nonlocal ran
        ran = True
        return {}

    collector = Collector()
    manager = make_manager(collector)
    manager.register("guarded", work, prepare=prepare)
    try:
        with pytest.raises(JobError, match="native libraries"):
            manager.start("job-guarded", "guarded", {})
    finally:
        manager.shutdown()

    assert ran is False


def test_fingerprint_is_cooperative() -> None:
    """A cancelled context raises before the next chunk is read."""
    cancel = threading.Event()

    def emitter(event: str, job_id: str, data: dict[str, Any]) -> None:
        if event == "job.progress":
            cancel.set()

    context = JobContext(
        job_id="job-c",
        job_type="media_fingerprint",
        _emit=emitter,
        _cancel=cancel,
    )
    with pytest.raises(JobCancelled):
        fingerprint(context, {"path": __file__})
