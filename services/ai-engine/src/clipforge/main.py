"""Shortcut engine process loop.

Contract:
- stdin: one JSON request per line.
- stdout: one JSON response/event per line, nothing else.
- stderr: human-readable diagnostics.

Jobs run on a worker thread so this loop stays responsive to ``job.cancel``
while work is in progress. All stdout writes go through one locked writer so
responses and job events can never interleave mid-line.
"""

from __future__ import annotations

import json
import logging
import os
import sys
import threading
from typing import Any, TextIO

from pydantic import ValidationError

from clipforge import __version__
from clipforge.api.router import MethodNotFound, RequestError, Router
from clipforge.core.logging import configure_logging
from clipforge.jobs import JobManager
from clipforge.jobs import fingerprint as fingerprint_job
from clipforge.jobs import highlights as highlights_job
from clipforge.jobs import ranking as ranking_job
from clipforge.jobs import reframe as reframe_job
from clipforge.jobs import scenes as scenes_job
from clipforge.jobs import transcription as transcription_job
from clipforge.protocol import ErrorBody, Event, Request, Response

logger = logging.getLogger(__name__)


class ProtocolFault(Exception):
    """A line that cannot be interpreted as a protocol request."""


class FrameWriter:
    """Serialises every stdout frame; safe to call from worker threads."""

    def __init__(self, writer: TextIO) -> None:
        self._writer = writer
        self._lock = threading.Lock()

    def _write(self, payload: dict[str, Any]) -> None:
        line = json.dumps(payload, ensure_ascii=False, separators=(",", ":")) + "\n"
        with self._lock:
            try:
                self._writer.write(line)
                self._writer.flush()
            except (BrokenPipeError, ValueError):
                # The client closed the pipe; there is nobody left to notify.
                logger.info("Protocol output is closed; dropping a frame.")

    def response(self, model: Response) -> None:
        self._write(model.model_dump(exclude_none=True))

    def event(self, event: str, job_id: str, data: dict[str, Any]) -> None:
        self._write(
            Event(event=event, job_id=job_id, data=data).model_dump(exclude_none=True)
        )


def _extract_id(line: str) -> str | None:
    try:
        value: Any = json.loads(line)
    except json.JSONDecodeError:
        return None
    if isinstance(value, dict):
        candidate = value.get("id")
        if isinstance(candidate, str) and 0 < len(candidate) <= 128:
            return candidate
    return None


def _error_response(request_id: str, code: str, message: str) -> Response:
    return Response(
        id=request_id,
        ok=False,
        error=ErrorBody(code=code, message=message),
    )


def handle_line(line: str, router: Router) -> tuple[Response | None, bool]:
    """Handle one line. Returns (response, should_exit)."""
    request: Request
    try:
        request = Request.model_validate_json(line)
    except ValidationError as error:
        request_id = _extract_id(line) or "unknown"
        details = "; ".join(
            f"{'.'.join(str(part) for part in err['loc'])}: {err['msg']}"
            for err in error.errors()
        )
        logger.warning("Rejected malformed request: %s", details)
        return _error_response(request_id, "INVALID_REQUEST", details), False

    logger.info("Request %s: %s", request.id, request.method)

    if request.method == "shutdown":
        return Response(
            id=request.id,
            ok=True,
            result={"message": "Shortcut engine shutting down."},
        ), True

    try:
        result = router.dispatch(request.method, request.params)
    except MethodNotFound as error:
        return _error_response(request.id, "METHOD_NOT_FOUND", str(error)), False
    except RequestError as error:
        return _error_response(request.id, error.code, error.message), False
    except Exception as error:  # noqa: BLE001 - must not kill the engine
        logger.exception("Unhandled error in method %s", request.method)
        return _error_response(
            request.id, "INTERNAL_ERROR", f"{type(error).__name__}: {error}"
        ), False

    return Response(id=request.id, ok=True, result=result), False


def serve(
    reader: TextIO,
    writer: TextIO,
    router: Router | None = None,
    jobs: JobManager | None = None,
) -> int:
    """Run the protocol loop until EOF or ``shutdown``."""
    frames = FrameWriter(writer)
    if jobs is None:
        jobs = JobManager(frames.event)
        fingerprint_job.register(jobs)
        transcription_job.register(jobs)
        scenes_job.register(jobs)
        highlights_job.register(jobs)
        ranking_job.register(jobs)
        reframe_job.register(jobs)
    if router is None:
        router = Router(jobs=jobs)

    try:
        for raw_line in reader:
            line = raw_line.strip()
            if not line:
                continue

            try:
                response, should_exit = handle_line(line, router)
            except Exception:  # noqa: BLE001 - last-resort guard
                logger.exception("Unexpected failure while handling a request")
                continue

            if response is not None:
                frames.response(response)

            if should_exit:
                logger.info("Shutdown requested.")
                return 0
    finally:
        jobs.shutdown()

    logger.info("stdin closed; stopping.")
    return 0


def main() -> int:
    configure_logging()

    # Windows pipes default to the console code page. Force UTF-8 on both
    # ends so paths, transcripts and JSON stay intact.
    sys.stdin.reconfigure(encoding="utf-8", errors="strict")  # type: ignore[attr-defined]
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")  # type: ignore[attr-defined]

    logger.info("Shortcut engine %s ready (pid %s).", __version__, os.getpid())
    return serve(sys.stdin, sys.stdout)


if __name__ == "__main__":
    sys.exit(main())
