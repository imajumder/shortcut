"""LLM re-ranking of heuristic highlight candidates.

The heuristic scorer already removed the low-value windows; this job only sees
the shortlist. A small local instruct model (GGUF via llama.cpp) ranks them and
writes a title, a summary and a reason for each.

The model is never trusted blindly: its JSON is parsed and validated, and a
malformed answer fails the job so the caller keeps the heuristic results. No
generated text is shown without passing that validation.
"""

from __future__ import annotations

import json
import logging
import os
import re
import threading
from pathlib import Path
from typing import Any

from clipforge.jobs import JobCancelled, JobContext, JobError

logger = logging.getLogger(__name__)

MAX_CANDIDATES = 12
MAX_EXCERPT_CHARS = 400
MAX_TITLE = 70
MAX_SUMMARY = 200
MAX_REASON = 180
MAX_TOKENS = 700
MODEL_NAME = "qwen2.5-1.5b-instruct"
OLLAMA_CHAT_URL = "http://127.0.0.1:11434/api/chat"
OLLAMA_TIMEOUT = 600.0

_MODEL_CACHE: dict[str, Any] = {}
_MODEL_LOCK = threading.Lock()

SYSTEM_PROMPT = (
    "You rank short-form video clip candidates. You are terse, factual and "
    "reply with JSON only."
)


def _candidate_text(candidate: dict[str, Any], index: int) -> str:
    start = candidate.get("startMs")
    end = candidate.get("endMs")
    excerpt = candidate.get("excerpt") or candidate.get("summary") or ""
    excerpt = " ".join(str(excerpt).split())[:MAX_EXCERPT_CHARS]
    return (
        f"[{index}] {_seconds(start)}-{_seconds(end)} | {excerpt}"
    )


def _seconds(value: Any) -> str:
    if not isinstance(value, int) or value < 0:
        return "?"
    total = value // 1000
    return f"{total // 60}:{total % 60:02d}"


def build_prompt(candidates: list[dict[str, Any]], max_selected: int) -> str:
    lines = [
        f"Choose the {max_selected} most engaging clip candidates and put them "
        "in order, best first.",
        "For each chosen candidate write a short title (max 60 chars), a one "
        "sentence summary and a reason.",
        "Criteria: a clear idea or story, a strong hook, and enough context to "
        "stand alone. Prefer variety over near-duplicates.",
        "",
        "Candidates:",
    ]
    lines.extend(_candidate_text(candidate, index) for index, candidate in enumerate(candidates))
    lines.extend(
        [
            "",
            "Reply with JSON only, exactly this shape:",
            '{"ranking": [{"index": 0, "score": 85, "title": "...", '
            '"summary": "...", "reason": "..."}]}',
            f"Include exactly {max_selected} entries, each index used once, "
            "score is 0-100.",
        ]
    )
    return "\n".join(lines)


def parse_ranking(text: str, candidate_count: int, max_selected: int) -> list[dict[str, Any]]:
    """Extract and validate the model's ranking. Raises JobError on garbage."""
    start = text.find("{")
    end = text.rfind("}")
    if start == -1 or end <= start:
        raise JobError("The model did not return JSON.")
    try:
        payload = json.loads(text[start : end + 1])
    except json.JSONDecodeError as error:
        raise JobError(f"The model returned invalid JSON: {error}") from error

    raw = payload.get("ranking") if isinstance(payload, dict) else None
    if not isinstance(raw, list):
        raise JobError("The model returned no ranking list.")

    seen: set[int] = set()
    result: list[dict[str, Any]] = []
    for item in raw:
        if not isinstance(item, dict):
            continue
        index = item.get("index")
        if not isinstance(index, int) or not 0 <= index < candidate_count or index in seen:
            continue
        title = _clean(item.get("title"), MAX_TITLE)
        summary = _clean(item.get("summary"), MAX_SUMMARY)
        reason = _clean(item.get("reason"), MAX_REASON)
        if not title or not summary or not reason:
            continue
        score = item.get("score")
        score = float(score) if isinstance(score, (int, float)) else 0.0
        seen.add(index)
        result.append(
            {
                "index": index,
                "score": max(0.0, min(100.0, score)),
                "title": title,
                "summary": summary,
                "reason": reason,
            }
        )
        if len(result) >= max_selected:
            break

    if not result:
        raise JobError("The model returned no usable ranking entries.")
    return result


def _clean(value: Any, limit: int) -> str:
    if not isinstance(value, str):
        return ""
    text = " ".join(value.split())
    # Strip markdown/quote noise small models like to add.
    text = text.strip("`'\" ")
    text = re.sub(r"^[#*\-\s]+", "", text)
    return text[:limit].strip()


def _require_model(params: dict[str, Any]) -> Path:
    raw = params.get("modelPath")
    if not isinstance(raw, str) or not raw:
        raise JobError("The job did not receive modelPath.")
    path = Path(raw)
    if not path.is_absolute() or not path.is_file():
        raise JobError("The language model file is missing. Install it in Settings.")
    return path


def _require_candidates(params: dict[str, Any]) -> list[dict[str, Any]]:
    raw = params.get("candidates")
    if not isinstance(raw, list) or not raw:
        raise JobError("No highlight candidates were provided.")
    if len(raw) > MAX_CANDIDATES:
        raise JobError(f"At most {MAX_CANDIDATES} candidates can be ranked.")
    for candidate in raw:
        if not isinstance(candidate, dict):
            raise JobError("A candidate is invalid.")
        if not isinstance(candidate.get("startMs"), int) or not isinstance(
            candidate.get("endMs"), int
        ):
            raise JobError("A candidate has an invalid time range.")
    return raw


def _require_max_selected(params: dict[str, Any]) -> int:
    value = params.get("maxSelected", 3)
    if not isinstance(value, int) or not 1 <= value <= MAX_CANDIDATES:
        raise JobError(f"maxSelected must be an integer between 1 and {MAX_CANDIDATES}.")
    return value


def _load_model(path: str) -> Any:
    """Load (or reuse) the GGUF model. Kept separate so tests can inject a fake."""
    with _MODEL_LOCK:
        cached = _MODEL_CACHE.get(path)
        if cached is not None:
            return cached
        try:
            from llama_cpp import Llama  # noqa: PLC0415 - heavy optional import
        except Exception as error:  # noqa: BLE001 - a broken native lib raises OSError too
            # A frozen bundle with missing llama.cpp DLLs raises FileNotFoundError,
            # not ImportError. Both mean the same thing to the user.
            raise JobError(f"Local ranking is unavailable: {error}") from error

        try:
            model = Llama(
                model_path=path,
                n_ctx=4096,
                n_threads=max(1, min(8, (os.cpu_count() or 4) - 2)),
                verbose=False,
            )
        except Exception as error:  # noqa: BLE001 - llama.cpp raises many types
            raise JobError(f"The language model could not be loaded: {error}") from error

        _MODEL_CACHE[path] = model
        return model


def _require_backend(params: dict[str, Any]) -> str:
    backend = params.get("backend", "gguf")
    if backend not in ("gguf", "ollama"):
        raise JobError("backend must be 'gguf' or 'ollama'.")
    return backend


def _ollama_model_name(params: dict[str, Any]) -> str:
    raw = params.get("modelName")
    if not isinstance(raw, str) or not raw.strip():
        raise JobError("No Ollama model was selected.")
    return raw.strip()


def _generate_ollama(ctx: JobContext, name: str, prompt: str) -> str:
    """Ask a local Ollama server for the ranking. Read-only, no pulls."""
    import json as _json  # noqa: PLC0415 - stdlib, kept local for symmetry
    import urllib.error  # noqa: PLC0415
    import urllib.request  # noqa: PLC0415

    payload = _json.dumps(
        {
            "model": name,
            "messages": [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": prompt},
            ],
            "stream": False,
            "options": {"temperature": 0.2, "num_predict": MAX_TOKENS},
        }
    ).encode("utf-8")
    request = urllib.request.Request(
        OLLAMA_CHAT_URL,
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )

    ctx.progress(0.2, "ranking with Ollama")
    try:
        with urllib.request.urlopen(request, timeout=OLLAMA_TIMEOUT) as response:
            body = _json.loads(response.read().decode("utf-8"))
    except urllib.error.URLError as error:
        raise JobError(f"Ollama is not reachable on this PC: {error}") from error
    except (ValueError, OSError) as error:
        raise JobError(f"Ollama returned an unexpected answer: {error}") from error

    ctx.check_cancelled()
    message = body.get("message") if isinstance(body, dict) else None
    content = message.get("content") if isinstance(message, dict) else None
    if not isinstance(content, str) or not content.strip():
        raise JobError("Ollama returned an empty answer.")
    return content


def rank(ctx: JobContext, params: dict[str, Any]) -> dict[str, Any]:
    backend = _require_backend(params)
    candidates = _require_candidates(params)
    max_selected = _require_max_selected(params)
    prompt = build_prompt(candidates, max_selected)

    if backend == "ollama":
        name = _ollama_model_name(params)
        response_text = _generate_ollama(ctx, name, prompt)
        model_label = f"ollama:{name}"
    else:
        model_path = _require_model(params)
        ctx.progress(0.02, "loading model")
        model = _load_model(str(model_path))
        ctx.check_cancelled()
        response_text = _generate(ctx, model, prompt)
        model_label = MODEL_NAME

    ctx.check_cancelled()
    ctx.progress(0.97, "validating")
    ranking = parse_ranking(response_text, len(candidates), max_selected)
    ctx.progress(1.0, "done")
    return {
        "ranking": ranking,
        "model": model_label,
        "candidateCount": len(candidates),
    }


def _generate(ctx: JobContext, model: Any, prompt: str) -> str:
    """Stream tokens so progress and cancellation are real."""
    try:
        stream = model.create_chat_completion(
            messages=[
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": prompt},
            ],
            max_tokens=MAX_TOKENS,
            temperature=0.2,
            top_p=0.9,
            stream=True,
        )

        chunks: list[str] = []
        generated = 0
        for part in stream:
            ctx.check_cancelled()
            choices = part.get("choices") if isinstance(part, dict) else None
            if not choices:
                continue
            delta = choices[0].get("delta") or {}
            text = delta.get("content")
            if text:
                chunks.append(text)
                generated += 1
                # 300 tokens is a realistic ceiling for this prompt; progress is
                # capped below completion until validation succeeds.
                ctx.progress(
                    0.05 + 0.9 * min(1.0, generated / 300.0), "ranking"
                )
        return "".join(chunks)
    except (JobError, JobCancelled):
        raise
    except Exception as error:  # noqa: BLE001 - llama.cpp raises many types
        raise JobError(f"The language model failed: {error}") from error


def register(manager: Any) -> None:
    manager.register("rank_highlights", rank, prepare=_prepare)


def _prepare() -> None:
    """Import native libraries on the protocol thread (see JobDefinition.prepare).

    Import failures are not fatal here: an Ollama backend does not need
    llama.cpp, and the GGUF path reports a precise error when it tries to load.
    Any exception is swallowed on purpose - a broken native library raises
    OSError/FileNotFoundError, and an unhandled error here would fail the whole
    ``job.start`` request instead of just the ranking.
    """
    try:
        import llama_cpp  # noqa: F401, PLC0415
    except Exception as error:  # noqa: BLE001 - see the docstring
        logger.warning("llama.cpp is not usable in this engine: %s", error)
