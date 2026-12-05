"""Request/response frames for ``clipforge.ipc/1``.

Every incoming frame is validated strictly. Unknown fields are rejected so an
older engine can never silently misread a newer request.
"""

from __future__ import annotations

from typing import Any, Literal

from pydantic import BaseModel, ConfigDict, Field, model_validator

from clipforge import PROTOCOL_VERSION

MessageType = Literal["request", "response", "event"]


class Request(BaseModel):
    model_config = ConfigDict(extra="forbid")

    protocol: Literal["clipforge.ipc/1"] = PROTOCOL_VERSION  # type: ignore[assignment]
    type: Literal["request"]
    id: str = Field(min_length=1, max_length=128)
    method: str = Field(min_length=1, max_length=128)
    params: dict[str, Any] = Field(default_factory=dict)


class ErrorBody(BaseModel):
    model_config = ConfigDict(extra="forbid")

    code: str
    message: str
    details: Any | None = None


class Response(BaseModel):
    model_config = ConfigDict(extra="forbid")

    protocol: Literal["clipforge.ipc/1"] = PROTOCOL_VERSION  # type: ignore[assignment]
    type: Literal["response"] = "response"
    id: str
    ok: bool
    result: dict[str, Any] | None = None
    error: ErrorBody | None = None

    @model_validator(mode="after")
    def _exactly_one_payload(self) -> "Response":
        if self.ok and self.error is not None:
            raise ValueError("A successful response cannot carry an error.")
        if not self.ok and self.error is None:
            raise ValueError("A failed response must carry an error.")
        return self


class Event(BaseModel):
    model_config = ConfigDict(extra="forbid")

    protocol: Literal["clipforge.ipc/1"] = PROTOCOL_VERSION  # type: ignore[assignment]
    type: Literal["event"] = "event"
    event: str = Field(min_length=1, max_length=128)
    job_id: str | None = None
    data: dict[str, Any] | None = None
