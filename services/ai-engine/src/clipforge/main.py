"""ClipForge AI engine process loop.

Contract:
- stdin: one JSON request per line.
- stdout: one JSON response/event per line, nothing else.
- stderr: human-readable diagnostics.

The loop is intentionally single-threaded for the foundation milestone. Job
execution with cancellation and progress events arrives in Milestone 3.
"""

from __future__ import annotations

import json
import logging
import os
import sys
from typing import Any, TextIO

from pydantic import ValidationError

from clipforge import __version__
from clipforge.api.router import MethodNotFound, Router
from clipforge.core.logging import configure_logging
from clipforge.protocol import ErrorBody, Request, Response

logger = logging.getLogger(__name__)


class ProtocolFault(Exception):
    """A line that cannot be interpreted as a protocol request."""


def _write(writer: TextIO, model: Response) -> None:
    payload = model.model_dump(exclude_none=True)
    writer.write(json.dumps(payload, ensure_ascii=False, separators=(",", ":")) + "\n")
    writer.flush()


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
            result={"message": "ClipForge AI engine shutting down."},
        ), True

    try:
        result = router.dispatch(request.method, request.params)
    except MethodNotFound as error:
        return _error_response(request.id, "METHOD_NOT_FOUND", str(error)), False
    except Exception as error:  # noqa: BLE001 - must not kill the engine
        logger.exception("Unhandled error in method %s", request.method)
        return _error_response(
            request.id, "INTERNAL_ERROR", f"{type(error).__name__}: {error}"
        ), False

    return Response(id=request.id, ok=True, result=result), False


def serve(reader: TextIO, writer: TextIO, router: Router | None = None) -> int:
    """Run the protocol loop until EOF or ``shutdown``."""
    router = router or Router()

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
            try:
                _write(writer, response)
            except BrokenPipeError:
                logger.info("Client closed the pipe; stopping.")
                return 0

        if should_exit:
            logger.info("Shutdown requested.")
            return 0

    logger.info("stdin closed; stopping.")
    return 0


def main() -> int:
    configure_logging()

    # Windows pipes default to the console code page. Force UTF-8 on both
    # ends so paths, transcripts and JSON stay intact.
    sys.stdin.reconfigure(encoding="utf-8", errors="strict")  # type: ignore[attr-defined]
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")  # type: ignore[attr-defined]

    logger.info("ClipForge AI engine %s ready (pid %s).", __version__, os.getpid())
    return serve(sys.stdin, sys.stdout)


if __name__ == "__main__":
    sys.exit(main())
