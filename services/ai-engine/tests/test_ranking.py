"""Tests for LLM re-ranking (a fake model, no weights needed)."""

from __future__ import annotations

import threading
from pathlib import Path
from typing import Any

import pytest

from clipforge.jobs import JobCancelled, JobContext, JobError
from clipforge.jobs import ranking
from clipforge.jobs.ranking import build_prompt, parse_ranking


def context(events: list[dict[str, Any]] | None = None) -> JobContext:
    def emit(event: str, job_id: str, data: dict[str, Any]) -> None:
        if events is not None and event == "job.progress":
            events.append(data)

    return JobContext(
        job_id="job-r",
        job_type="rank_highlights",
        _emit=emit,
        _cancel=threading.Event(),
    )


class FakeModel:
    def __init__(self, response: str) -> None:
        self.response = response
        self.calls: list[dict[str, Any]] = []

    def create_chat_completion(self, **kwargs: Any) -> Any:
        self.calls.append(kwargs)
        assert kwargs["stream"] is True

        def chunks() -> Any:
            for word in self.response.split(" "):
                yield {"choices": [{"delta": {"content": word + " "}}]}

        return chunks()


CANDIDATES = [
    {"startMs": 0, "endMs": 5_000, "excerpt": "Welcome to the show."},
    {"startMs": 5_000, "endMs": 12_000, "excerpt": "How to edit faster?"},
    {"startMs": 40_000, "endMs": 46_000, "excerpt": "Three important steps."},
]


def model_file(tmp_path: Path) -> Path:
    path = tmp_path / "model.gguf"
    path.write_bytes(b"GGUF")
    return path


def test_prompt_lists_every_candidate_and_the_shape() -> None:
    prompt = build_prompt(CANDIDATES, 2)
    assert "[0] 0:00-0:05" in prompt
    assert "[2] 0:40-0:46" in prompt
    assert '"ranking"' in prompt
    assert "exactly 2 entries" in prompt


def test_parses_and_validates_a_ranking() -> None:
    text = (
        "Sure! ```json\n"
        '{"ranking": ['
        '{"index": 1, "score": 92, "title": "Edit faster", "summary": "A tip.", "reason": "Clear hook."},'
        '{"index": 2, "score": 75, "title": "Three steps", "summary": "A list.", "reason": "Useful."},'
        '{"index": 1, "score": 10, "title": "Duplicate", "summary": "x", "reason": "x"}'
        "]}\n```"
    )
    ranking = parse_ranking(text, len(CANDIDATES), 3)
    assert [item["index"] for item in ranking] == [1, 2]
    assert ranking[0]["score"] == 92.0
    assert ranking[0]["title"] == "Edit faster"


def test_respects_the_selected_limit() -> None:
    text = (
        '{"ranking": ['
        '{"index": 0, "score": 10, "title": "a", "summary": "a", "reason": "a"},'
        '{"index": 1, "score": 20, "title": "b", "summary": "b", "reason": "b"}'
        "]}"
    )
    assert len(parse_ranking(text, 3, 1)) == 1


def test_rejects_garbage_and_out_of_range_entries() -> None:
    with pytest.raises(JobError, match="did not return JSON"):
        parse_ranking("no json here", 3, 3)
    with pytest.raises(JobError, match="invalid JSON"):
        parse_ranking('{"ranking": [}', 3, 3)
    with pytest.raises(JobError, match="no ranking list"):
        parse_ranking('{"other": []}', 3, 3)
    with pytest.raises(JobError, match="no usable"):
        parse_ranking(
            '{"ranking": [{"index": 9, "score": 1, "title": "x", "summary": "x", "reason": "x"}]}',
            3,
            3,
        )


def test_rank_runs_the_model_and_reports_progress(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    fake = FakeModel(
        '{"ranking": [{"index": 1, "score": 90, "title": "Faster edits", '
        '"summary": "A practical tip.", "reason": "Strong hook."}]}'
    )
    monkeypatch.setattr(ranking, "_load_model", lambda _: fake)
    events: list[dict[str, Any]] = []

    result = ranking.rank(
        context(events),
        {
            "modelPath": str(model_file(tmp_path)),
            "candidates": CANDIDATES,
            "maxSelected": 1,
        },
    )

    assert result["ranking"][0]["index"] == 1
    assert result["model"] == ranking.MODEL_NAME
    assert result["candidateCount"] == 3
    assert len(fake.calls) == 1
    progress = [event["progress"] for event in events]
    assert progress == sorted(progress)
    assert progress[-1] == 1.0


def test_rank_rejects_bad_inputs(tmp_path: Path) -> None:
    model = str(model_file(tmp_path))
    with pytest.raises(JobError, match="modelPath"):
        ranking.rank(context(), {"candidates": CANDIDATES})
    with pytest.raises(JobError, match="missing"):
        ranking.rank(
            context(),
            {"modelPath": str(tmp_path / "nope.gguf"), "candidates": CANDIDATES},
        )
    with pytest.raises(JobError, match="No highlight candidates"):
        ranking.rank(context(), {"modelPath": model, "candidates": []})
    with pytest.raises(JobError, match="maxSelected"):
        ranking.rank(
            context(),
            {"modelPath": model, "candidates": CANDIDATES, "maxSelected": 0},
        )
    too_many = CANDIDATES * 5
    with pytest.raises(JobError, match="At most"):
        ranking.rank(context(), {"modelPath": model, "candidates": too_many})


def test_rank_is_cancellable_while_generating(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    cancel = threading.Event()

    def emit(event: str, job_id: str, data: dict[str, Any]) -> None:
        if event == "job.progress" and data.get("stage") == "ranking":
            cancel.set()

    monkeypatch.setattr(ranking, "_load_model", lambda _: FakeModel('{"ranking": []}'))
    ctx = JobContext(
        job_id="job-r",
        job_type="rank_highlights",
        _emit=emit,
        _cancel=cancel,
    )

    with pytest.raises(JobCancelled):
        ranking.rank(
            ctx,
            {
                "modelPath": str(model_file(tmp_path)),
                "candidates": CANDIDATES,
                "maxSelected": 1,
            },
        )
