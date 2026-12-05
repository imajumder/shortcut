"""Method dispatch for the engine protocol."""

from __future__ import annotations

import logging
from typing import Any, Callable

from clipforge import __version__
from clipforge.core.capabilities import collect_capabilities
from clipforge.protocol import PROTOCOL_VERSION

logger = logging.getLogger(__name__)

Handler = Callable[[dict[str, Any]], dict[str, Any]]


class MethodNotFound(Exception):
    """Raised when a request names an unsupported method."""


class Router:
    def __init__(self) -> None:
        self._handlers: dict[str, Handler] = {
            "ping": self._ping,
            "capabilities": self._capabilities,
        }

    def dispatch(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        handler = self._handlers.get(method)
        if handler is None:
            raise MethodNotFound(f"Unknown method: {method}")
        return handler(params)

    @staticmethod
    def _ping(params: dict[str, Any]) -> dict[str, Any]:
        capabilities = collect_capabilities()
        return {
            "engineVersion": __version__,
            "pythonVersion": capabilities["pythonVersion"],
            "protocol": PROTOCOL_VERSION,
            "platform": capabilities["platform"],
            "capabilities": capabilities,
        }

    @staticmethod
    def _capabilities(params: dict[str, Any]) -> dict[str, Any]:
        return collect_capabilities()
