"""Locate the likely subject in a video frame.

OpenCV is the only vision dependency, and its feature set varies: OpenCV 5
dropped the Haar ``CascadeClassifier``. This module therefore always returns an
answer: a detected face when the cascade exists, otherwise the horizontal band
with the most visual activity (edges), which is a decent proxy for "where
something is happening" in both talking-head and action footage.

Nothing here is a neural model, and the returned confidence says how strong the
evidence is - 0 means the frame is essentially static.
"""

from __future__ import annotations

from typing import Any

_CASCADE: Any = None
_CASCADE_CHECKED = False


def _face_cascade(cv2: Any) -> Any:
    """The Haar face cascade, or None when this OpenCV build does not have it."""
    global _CASCADE, _CASCADE_CHECKED
    if _CASCADE_CHECKED:
        return _CASCADE
    _CASCADE_CHECKED = True

    classifier = getattr(cv2, "CascadeClassifier", None)
    data = getattr(cv2, "data", None)
    if classifier is None or data is None:
        return None
    try:
        cascade = classifier(
            data.haarcascades + "haarcascade_frontalface_default.xml"
        )
        _CASCADE = None if cascade.empty() else cascade
    except Exception:  # noqa: BLE001 - a missing cascade is not fatal
        _CASCADE = None
    return _CASCADE


def detect_subject(cv2: Any, np: Any, frame: Any) -> tuple[float, float, str]:
    """Return ``(center_x 0..1, confidence 0..1, label)`` for one frame."""
    height, width = frame.shape[:2]
    if width <= 0 or height <= 0:
        return 0.5, 0.0, "static"
    gray = cv2.cvtColor(frame, cv2.COLOR_BGR2GRAY)

    cascade = _face_cascade(cv2)
    if cascade is not None:
        faces = cascade.detectMultiScale(
            gray,
            scaleFactor=1.1,
            minNeighbors=5,
            minSize=(max(24, height // 12), max(24, height // 12)),
        )
        if len(faces) > 0:
            x, _y, w, h = max(faces, key=lambda face: int(face[2]) * int(face[3]))
            center = min(1.0, max(0.0, (x + w / 2) / width))
            # A face that fills a quarter of the frame is a strong subject.
            ratio = min(1.0, (w * h) / float(width * height) * 4.0)
            return float(center), float(ratio), "subject"

    # Visual-activity fallback: where the edges are.
    edges = cv2.Canny(gray, 60, 160).astype(np.float32)
    columns = edges.mean(axis=0)
    if columns.size == 0:
        return 0.5, 0.0, "static"

    kernel_size = max(3, width // 20)
    kernel = np.ones(kernel_size, dtype=np.float32) / kernel_size
    smooth = np.convolve(columns, kernel, mode="same")
    peak = float(smooth.max())
    if peak <= 0.5:
        return 0.5, 0.0, "static"

    center = float(np.argmax(smooth)) / max(1, width - 1)
    confidence = min(1.0, peak / 30.0)
    label = "action" if confidence > 0.25 else "static"
    return float(min(1.0, max(0.0, center))), float(confidence), label
