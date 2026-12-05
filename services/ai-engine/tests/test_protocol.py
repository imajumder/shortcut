"""Protocol and dispatch tests for the ClipForge AI engine."""

from __future__ import annotations

import io
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

from clipforge.api.router import MethodNotFound, Router
from clipforge.main import handle_line, serve
from clipforge.protocol import PROTOCOL_VERSION, Request


def frame(method: str = "ping", request_id: str = "req-1", **extra: object) -> str:
    payload = {
        "protocol": PROTOCOL_VERSION,
        "type": "request",
        "id": request_id,
        "method": method,
        "params": {},
    }
    payload.update(extra)
    return json.dumps(payload)


def test_ping_returns_real_environment_data() -> None:
    response, should_exit = handle_line(frame("ping"), Router())

    assert should_exit is False
    assert response is not None
    assert response.ok is True
    assert response.result is not None
    assert response.result["protocol"] == PROTOCOL_VERSION
    assert isinstance(response.result["pythonVersion"], str)
    assert "packages" in response.result["capabilities"]


def test_unknown_method_is_reported() -> None:
    response, should_exit = handle_line(frame("not_a_method"), Router())

    assert should_exit is False
    assert response is not None
    assert response.ok is False
    assert response.error is not None
    assert response.error.code == "METHOD_NOT_FOUND"


def test_malformed_request_keeps_the_id_when_possible() -> None:
    line = json.dumps(
        {
            "protocol": PROTOCOL_VERSION,
            "type": "request",
            "id": "bad-1",
            "method": "ping",
            "params": {},
            "extra": True,
        }
    )
    response, _ = handle_line(line, Router())

    assert response is not None
    assert response.id == "bad-1"
    assert response.ok is False
    assert response.error is not None
    assert response.error.code == "INVALID_REQUEST"


def test_unknown_protocol_is_rejected() -> None:
    response, _ = handle_line(frame("ping", protocol="other/9"), Router())

    assert response is not None
    assert response.ok is False
    assert response.error is not None
    assert response.error.code == "INVALID_REQUEST"


def test_shutdown_exits_after_acknowledging() -> None:
    response, should_exit = handle_line(frame("shutdown"), Router())

    assert should_exit is True
    assert response is not None
    assert response.ok is True


def test_serve_writes_only_json_lines_and_stops_on_shutdown() -> None:
    requests = "\n".join([frame("ping"), frame("shutdown")]) + "\n"
    reader = io.StringIO(requests)
    writer = io.StringIO()

    exit_code = serve(reader, writer)
    assert exit_code == 0

    lines = [line for line in writer.getvalue().splitlines() if line]
    assert len(lines) == 2
    payloads = [json.loads(line) for line in lines]
    assert all(payload["protocol"] == PROTOCOL_VERSION for payload in payloads)
    assert payloads[0]["ok"] is True
    assert payloads[1]["ok"] is True
    assert payloads[0]["type"] == "response"


def test_request_model_is_strict() -> None:
    with pytest.raises(Exception):
        Request.model_validate(
            {
                "protocol": PROTOCOL_VERSION,
                "type": "request",
                "id": "",
                "method": "ping",
            }
        )


def test_router_rejects_unknown_method() -> None:
    with pytest.raises(MethodNotFound):
        Router().dispatch("nope", {})


def test_module_entry_point_responds_over_a_real_pipe() -> None:
    """Guards the exact command Rust spawns: ``python -m clipforge.main``.

    A missing ``if __name__ == "__main__"`` guard would exit silently and leave
    the desktop app waiting, so this is tested against a real subprocess.
    """
    src = Path(__file__).resolve().parents[1] / "src"
    request = frame("shutdown", request_id="entry-1")
    env = {**os.environ, "PYTHONPATH": str(src)}

    completed = subprocess.run(
        [sys.executable, "-m", "clipforge.main"],
        input=request + "\n",
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=30,
        env=env,
        check=False,
    )

    assert completed.returncode == 0, completed.stderr
    lines = [line for line in completed.stdout.splitlines() if line]
    assert len(lines) == 1
    payload = json.loads(lines[0])
    assert payload["protocol"] == PROTOCOL_VERSION
    assert payload["id"] == "entry-1"
    assert payload["ok"] is True
