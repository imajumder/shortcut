import { useEffect, useState } from "react";
import { Plus, Trash2, Wand2 } from "lucide-react";
import { api, toApiError } from "../../services/api";
import { useAppStore } from "../../stores/appStore";
import type {
  ClipDetail,
  ClipOptions,
  SubtitleRecord,
  UpdateClipInput,
} from "../../types";
import { formatDuration } from "../../utils/format";
import { Button } from "../common/Button";
import { Modal } from "../common/Modal";

interface ClipEditorModalProps {
  clip: ClipDetail;
  durationMs: number | null;
  options: ClipOptions | null;
  playerTimeMs: () => number | null;
  onClose: () => void;
  onSave: (clipId: string, input: UpdateClipInput) => Promise<ClipDetail | null>;
  onDelete: (clipId: string) => Promise<boolean>;
}

interface SegmentDraft {
  start: string;
  end: string;
}

const DEFAULT_ASPECT_RATIOS = ["9:16", "4:5", "1:1", "16:9"];
const DEFAULT_CROP_MODES = ["center", "top", "bottom"];

function toSeconds(ms: number): string {
  return (ms / 1000).toFixed(2);
}

export function ClipEditorModal({
  clip,
  durationMs,
  options,
  playerTimeMs,
  onClose,
  onSave,
  onDelete,
}: ClipEditorModalProps) {
  const [name, setName] = useState(clip.name);
  const [title, setTitle] = useState(clip.title);
  const [description, setDescription] = useState(clip.description);
  const [aspectRatio, setAspectRatio] = useState(clip.aspectRatio);
  const [cropMode, setCropMode] = useState(clip.cropMode);
  const [segments, setSegments] = useState<SegmentDraft[]>(
    clip.segments.map((segment) => ({
      start: toSeconds(segment.startMs),
      end: toSeconds(segment.endMs),
    })),
  );
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmingDelete, setConfirmingDelete] = useState(false);

  const pushToast = useAppStore((state) => state.pushToast);
  const [captions, setCaptions] = useState<SubtitleRecord | null>(null);
  const [captionText, setCaptionText] = useState("");
  const [captionBusy, setCaptionBusy] = useState(false);

  // Load saved captions for this clip without setting state synchronously.
  useEffect(() => {
    let active = true;
    api.getClipCaptions(clip.id).then(
      (record) => {
        if (!active || !record) return;
        setCaptions(record);
        setCaptionText(record.content);
      },
      () => {
        // A missing caption row is normal; real errors surface on actions.
      },
    );
    return () => {
      active = false;
    };
  }, [clip.id]);

  const runCaptionAction = async (
    action: () => Promise<SubtitleRecord | boolean>,
  ) => {
    setCaptionBusy(true);
    try {
      const result = await action();
      if (typeof result === "boolean") {
        setCaptions(null);
        setCaptionText("");
      } else {
        setCaptions(result);
        setCaptionText(result.content);
      }
    } catch (actionError) {
      pushToast({
        kind: "error",
        title: "Caption action failed",
        detail: toApiError(actionError).message,
      });
    } finally {
      setCaptionBusy(false);
    }
  };

  const aspectRatios = options?.aspectRatios ?? DEFAULT_ASPECT_RATIOS;
  const cropModes = options?.cropModes ?? DEFAULT_CROP_MODES;
  const maxSegments = options?.maxSegments ?? 50;

  const parsed = segments.map((segment) => ({
    startMs: Math.round(Number(segment.start) * 1000),
    endMs: Math.round(Number(segment.end) * 1000),
  }));
  const validSegments = parsed.filter(
    (segment) =>
      Number.isFinite(segment.startMs) &&
      Number.isFinite(segment.endMs) &&
      segment.startMs >= 0 &&
      segment.endMs > segment.startMs,
  );
  const totalMs = validSegments.reduce(
    (total, segment) => total + (segment.endMs - segment.startMs),
    0,
  );

  const updateSegment = (index: number, key: keyof SegmentDraft, value: string) =>
    setSegments((current) =>
      current.map((segment, position) =>
        position === index ? { ...segment, [key]: value } : segment,
      ),
    );

  const addSegment = () => {
    setError(null);
    const now = playerTimeMs();
    const lastEnd = validSegments.length
      ? Math.max(...validSegments.map((segment) => segment.endMs))
      : 0;
    const start = now ?? lastEnd;
    if (durationMs !== null && start >= durationMs) {
      setError("Move the player before the end of the file to add a segment.");
      return;
    }
    const end =
      durationMs !== null
        ? Math.min(durationMs, start + 10_000)
        : start + 10_000;
    setSegments((current) => [
      ...current,
      { start: toSeconds(start), end: toSeconds(end) },
    ]);
  };

  const removeSegment = (index: number) =>
    setSegments((current) => current.filter((_, position) => position !== index));

  const save = async () => {
    setError(null);
    const trimmedName = name.trim();
    if (!trimmedName) {
      setError("Give the clip a name.");
      return;
    }
    if (segments.length === 0) {
      setError("A clip needs at least one segment.");
      return;
    }
    if (validSegments.length !== segments.length) {
      setError("Every segment must end after it starts.");
      return;
    }
    if (
      durationMs !== null &&
      validSegments.some((segment) => segment.endMs > durationMs + 500)
    ) {
      setError("A segment extends past the end of the source file.");
      return;
    }

    setSaving(true);
    try {
      const saved = await onSave(clip.id, {
        name: trimmedName,
        title: title.trim(),
        description: description.trim(),
        aspectRatio,
        cropMode,
        segments: validSegments,
      });
      if (saved) onClose();
    } finally {
      setSaving(false);
    }
  };

  const remove = async () => {
    if (!confirmingDelete) {
      setConfirmingDelete(true);
      return;
    }
    setSaving(true);
    try {
      const deleted = await onDelete(clip.id);
      if (deleted) onClose();
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open
      title="Edit clip"
      description="Clips reference ranges of the source file. Nothing is copied or modified."
      onClose={onClose}
      footer={
        <>
          <Button
            variant="danger"
            icon={<Trash2 size={14} />}
            onClick={() => void remove()}
            loading={saving && confirmingDelete}
          >
            {confirmingDelete ? "Confirm delete" : "Delete clip"}
          </Button>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" onClick={() => void save()} loading={saving}>
            Save clip
          </Button>
        </>
      }
    >
      <div className="form">
        <label className="field">
          <span className="field__label">Name</span>
          <input
            className="input"
            value={name}
            maxLength={120}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <label className="field">
          <span className="field__label">Title</span>
          <input
            className="input"
            value={title}
            maxLength={200}
            onChange={(event) => setTitle(event.target.value)}
          />
        </label>
        <label className="field">
          <span className="field__label">Description</span>
          <textarea
            className="input input--textarea"
            rows={2}
            value={description}
            maxLength={2000}
            onChange={(event) => setDescription(event.target.value)}
          />
        </label>

        <div className="field-row">
          <label className="field">
            <span className="field__label">Aspect ratio</span>
            <select
              className="input"
              value={aspectRatio}
              onChange={(event) => setAspectRatio(event.target.value)}
            >
              {aspectRatios.map((ratio) => (
                <option key={ratio} value={ratio}>
                  {ratio}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span className="field__label">Crop</span>
            <select
              className="input"
              value={cropMode}
              onChange={(event) => setCropMode(event.target.value)}
            >
              {cropModes.map((mode) => (
                <option key={mode} value={mode}>
                  {mode}
                </option>
              ))}
            </select>
          </label>
        </div>

        <div className="segment-editor">
          <div className="segment-editor__head">
            <span className="field__label">
              Segments · {formatDuration(totalMs)} total
            </span>
            <Button
              size="sm"
              variant="ghost"
              icon={<Plus size={14} />}
              disabled={segments.length >= maxSegments}
              onClick={addSegment}
            >
              Add from player
            </Button>
          </div>

          {segments.map((segment, index) => (
            <div className="segment-row" key={index}>
              <span className="segment-row__index">{index + 1}</span>
              <label className="segment-row__field">
                <span>Start (s)</span>
                <input
                  className="input"
                  type="number"
                  min={0}
                  step={0.1}
                  value={segment.start}
                  onChange={(event) =>
                    updateSegment(index, "start", event.target.value)
                  }
                />
              </label>
              <label className="segment-row__field">
                <span>End (s)</span>
                <input
                  className="input"
                  type="number"
                  min={0}
                  step={0.1}
                  value={segment.end}
                  onChange={(event) =>
                    updateSegment(index, "end", event.target.value)
                  }
                />
              </label>
              <Button
                variant="ghost"
                size="sm"
                aria-label={`Remove segment ${index + 1}`}
                icon={<Trash2 size={14} />}
                disabled={segments.length <= 1}
                onClick={() => removeSegment(index)}
              />
            </div>
          ))}
          <p className="segment-editor__hint">
            “Add from player” starts at the current playback position and runs
            for 10 seconds (or to the end of the file).
          </p>
        </div>

        <div className="segment-editor">
          <div className="segment-editor__head">
            <span className="field__label">
              Captions{captions ? " · saved" : ""}
            </span>
            <div className="caption-actions">
              <Button
                size="sm"
                variant="secondary"
                icon={<Wand2 size={14} />}
                loading={captionBusy}
                onClick={() =>
                  void runCaptionAction(() => api.generateClipCaptions(clip.id))
                }
              >
                Auto caption
              </Button>
              {captions ? (
                <>
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={captionBusy || !captionText.trim()}
                    onClick={() =>
                      void runCaptionAction(() =>
                        api.saveClipCaptions(clip.id, captionText),
                      )
                    }
                  >
                    Save captions
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    icon={<Trash2 size={13} />}
                    disabled={captionBusy}
                    onClick={() =>
                      void runCaptionAction(() =>
                        api.deleteClipCaptions(clip.id),
                      )
                    }
                  >
                    Remove
                  </Button>
                </>
              ) : null}
            </div>
          </div>

          <textarea
            className="input input--textarea caption-textarea"
            rows={6}
            spellCheck={false}
            placeholder="No captions yet. Auto caption builds SRT cues from this clip's transcript segments."
            value={captionText}
            onChange={(event) => setCaptionText(event.target.value)}
          />
          <p className="segment-editor__hint">
            Auto caption needs a transcript. Cues are remapped onto this clip's
            edited timeline and burned into exports. You can edit the SRT text
            before saving; invalid timing is rejected.
          </p>
        </div>

        {error ? <p className="notice notice--error notice--inline">{error}</p> : null}
      </div>
    </Modal>
  );
}
