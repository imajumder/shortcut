"""Background job execution for the engine.

Jobs run on a small worker pool while the protocol loop keeps reading stdin, so
a ``job.cancel`` request can be handled while work is in progress. Progress and
terminal events are written as protocol ``event`` frames.

Nothing here fabricates progress: a job reports the fraction of real work it has
completed, and cancellation is cooperative between units of work.
"""

from __future__ import annotations

import logging
import threading
import time
from concurrent.futures import Future, ThreadPoolExecutor
from dataclasses import dataclass, field
from typing import Any, Callable

logger = logging.getLogger(__name__)

EventEmitter = Callable[[str, str, dict[str, Any]], None]
JobHandler = Callable[["JobContext", dict[str, Any]], dict[str, Any]]
PrepareHook = Callable[[], None]


@dataclass(frozen=True)
class JobDefinition:
    run: JobHandler
    # Runs on the protocol thread before the worker starts. Importing native
    # ML extensions (numpy, onnxruntime, ctranslate2) from a worker while the
    # main thread is blocked reading stdin can deadlock on Windows; preparing
    # them here avoids that.
    prepare: PrepareHook | None = None

# Minimum fraction change and time between progress frames. Keeps stdout small
# without hiding real movement.
_PROGRESS_STEP = 0.01
_PROGRESS_INTERVAL = 0.1


class JobCancelled(Exception):
    """Raised cooperatively when a job notices it has been cancelled."""


class JobError(Exception):
    """An expected, user-readable job failure."""


@dataclass
class JobContext:
    job_id: str
    job_type: str
    _emit: EventEmitter
    _cancel: threading.Event
    _last_progress: float = -1.0
    _last_emit: float = 0.0
    _last_stage: str | None = None
    _lock: threading.Lock = field(default_factory=threading.Lock)

    def check_cancelled(self) -> None:
        if self._cancel.is_set():
            raise JobCancelled()

    def progress(self, fraction: float, stage: str | None = None) -> None:
        """Report completed work in ``[0, 1]``. Coalesces tiny updates."""
        value = max(0.0, min(1.0, float(fraction)))
        with self._lock:
            now = time.monotonic()
            stage_changed = stage is not None and stage != self._last_stage
            advanced = value - self._last_progress >= _PROGRESS_STEP
            due = now - self._last_emit >= _PROGRESS_INTERVAL
            if value < 1.0 and not stage_changed and not (advanced and due):
                return
            self._last_progress = value
            self._last_emit = now
            if stage is not None:
                self._last_stage = stage
        self._emit(
            "job.progress",
            self.job_id,
            {"progress": value, "stage": stage or self._last_stage},
        )

    def emit(self, event: str, data: dict[str, Any]) -> None:
        self._emit(event, self.job_id, data)


class JobManager:
    """Runs registered job types sequentially and tracks them for cancellation."""

    def __init__(
        self,
        emit: EventEmitter,
        *,
        max_workers: int = 1,
        registry: dict[str, JobHandler] | None = None,
    ) -> None:
        self._emit = emit
        self._executor = ThreadPoolExecutor(
            max_workers=max_workers, thread_name_prefix="clipforge-job"
        )
        self._lock = threading.Lock()
        self._running: dict[str, threading.Event] = {}
        self._futures: dict[str, Future[None]] = {}
        self._closed = False
        self._registry: dict[str, JobDefinition] = {
            job_type: definition
            if isinstance(definition, JobDefinition)
            else JobDefinition(run=definition)
            for job_type, definition in (registry or {}).items()
        }

    def register(
        self, job_type: str, handler: JobHandler, prepare: PrepareHook | None = None
    ) -> None:
        self._registry[job_type] = JobDefinition(run=handler, prepare=prepare)

    def supported_types(self) -> list[str]:
        return sorted(self._registry)

    def start(self, job_id: str, job_type: str, params: dict[str, Any]) -> None:
        definition = self._registry.get(job_type)
        if definition is None:
            raise JobError(
                f"Unknown job type '{job_type}'. Supported: {', '.join(self.supported_types()) or 'none'}."
            )

        # Prepare hook runs on the caller (protocol) thread, before a worker
        # touches native ML libraries. See JobDefinition.prepare.
        if definition.prepare is not None:
            definition.prepare()

        with self._lock:
            if self._closed:
                raise JobError("The engine is shutting down.")
            if job_id in self._running:
                raise JobError(f"Job {job_id} is already running.")
            cancel = threading.Event()
            self._running[job_id] = cancel
            future = self._executor.submit(
                self._run, job_id, job_type, definition.run, params, cancel
            )
            self._futures[job_id] = future

    def cancel(self, job_id: str) -> bool:
        with self._lock:
            cancel = self._running.get(job_id)
        if cancel is None:
            return False
        cancel.set()
        logger.info("Cancellation requested for job %s", job_id)
        return True

    def shutdown(self, timeout: float = 3.0) -> None:
        with self._lock:
            self._closed = True
            cancels = list(self._running.values())
        for cancel in cancels:
            cancel.set()
        self._executor.shutdown(wait=False, cancel_futures=True)

        deadline = time.monotonic() + timeout
        with self._lock:
            futures = list(self._futures.values())
        for future in futures:
            remaining = max(0.0, deadline - time.monotonic())
            try:
                future.result(timeout=remaining)
            except Exception:  # noqa: BLE001 - shutdown must not raise
                break

    def _run(
        self,
        job_id: str,
        job_type: str,
        handler: JobHandler,
        params: dict[str, Any],
        cancel: threading.Event,
    ) -> None:
        context = JobContext(job_id=job_id, job_type=job_type, _emit=self._emit, _cancel=cancel)
        try:
            self._emit("job.started", job_id, {"jobType": job_type})
            if cancel.is_set():
                raise JobCancelled()
            result = handler(context, params)
            if cancel.is_set():
                raise JobCancelled()
            self._emit("job.completed", job_id, {"result": result})
        except JobCancelled:
            logger.info("Job %s cancelled", job_id)
            self._emit("job.cancelled", job_id, {})
        except JobError as error:
            logger.warning("Job %s failed: %s", job_id, error)
            self._emit("job.failed", job_id, {"message": str(error)})
        except Exception as error:  # noqa: BLE001 - a job must not kill the engine
            logger.exception("Job %s crashed", job_id)
            self._emit(
                "job.failed",
                job_id,
                {"message": f"{type(error).__name__}: {error}"},
            )
        finally:
            with self._lock:
                self._running.pop(job_id, None)
                self._futures.pop(job_id, None)
