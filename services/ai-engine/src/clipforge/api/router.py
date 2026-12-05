"""Method dispatch for the engine protocol."""

from __future__ import annotations

import logging
from typing import Any, Callable

from clipforge import __version__
from clipforge.core.capabilities import collect_capabilities
from clipforge.jobs import JobError, JobManager
from clipforge.protocol import PROTOCOL_VERSION

logger = logging.getLogger(__name__)

Handler = Callable[[dict[str, Any]], dict[str, Any]]


class MethodNotFound(Exception):
    """Raised when a request names an unsupported method."""


class RequestError(Exception):
    """A request that was understood but rejected with a specific code."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code
        self.message = message


class Router:
    def __init__(self, jobs: JobManager | None = None) -> None:
        self._jobs = jobs
        self._handlers: dict[str, Handler] = {
            "ping": self._ping,
            "capabilities": self._capabilities,
            "job.start": self._start_job,
            "job.cancel": self._cancel_job,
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

    def _require_jobs(self) -> JobManager:
        if self._jobs is None:
            raise RequestError("JOBS_UNAVAILABLE", "The job manager is not running.")
        return self._jobs

    def _start_job(self, params: dict[str, Any]) -> dict[str, Any]:
        jobs = self._require_jobs()
        job_id = params.get("jobId")
        job_type = params.get("jobType")
        job_params = params.get("params", {})
        if not isinstance(job_id, str) or not job_id:
            raise RequestError("INVALID_PARAMS", "jobId must be a non-empty string.")
        if not isinstance(job_type, str) or not job_type:
            raise RequestError("INVALID_PARAMS", "jobType must be a non-empty string.")
        if not isinstance(job_params, dict):
            raise RequestError("INVALID_PARAMS", "params must be an object.")

        try:
            jobs.start(job_id, job_type, job_params)
        except JobError as error:
            raise RequestError("JOB_REJECTED", str(error)) from error

        return {"accepted": True, "jobId": job_id, "jobType": job_type}

    def _cancel_job(self, params: dict[str, Any]) -> dict[str, Any]:
        jobs = self._require_jobs()
        job_id = params.get("jobId")
        if not isinstance(job_id, str) or not job_id:
            raise RequestError("INVALID_PARAMS", "jobId must be a non-empty string.")
        return {"cancelled": jobs.cancel(job_id)}
