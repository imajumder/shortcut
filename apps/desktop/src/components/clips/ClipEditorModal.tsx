import { useEffect, useState } from "react";
import { Focus, Plus, Redo2, Scissors, Trash2, Undo2, Wand2 } from "lucide-react";
import { api, toApiError } from "../../services/api";
import { useAppStore } from "../../stores/appStore";
import type {
  ClipDetail,
  ClipOptions,
  SubtitleRecord,
  TranscriptRecord,
  UpdateClipInput,
} from "../../types";
import { formatDuration } from "../../utils/format";
import { Button } from "../common/Button";
import { Modal } from "../common/Modal";
import { Waveform } from "./Waveform";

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
const DEFAULT_CROP_MODES = [
  "blur",
  "fit",
  "center",
  "top",
  "bottom",
  "left",
  "right",
  "smart",
];
const CAPTION_STYLES = [
  { id: "clean", label: "Clean (plain subtitles)" },
  { id: "bold-pop", label: "Bold pop (active word highlighted)" },
  { id: "karaoke", label: "Karaoke (words fill as spoken)" },
] as const;

function captionPreset(styleJson: string | undefined): string {
  if (!styleJson) return "clean";
  try {
    const value = JSON.parse(styleJson) as { preset?: unknown };
    return typeof value.preset === "string" ? value.preset : "clean";
  } catch {
    return "clean";
  }
}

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

  // ---- Undo / redo ------------------------------------------------------
  // One snapshot of every editable field. Discrete actions push a snapshot
  // immediately; typing and dragging coalesce so Ctrl+Z undoes a gesture, not
  // a single character.
  interface EditorSnapshot {
    name: string;
    title: string;
    description: string;
    aspectRatio: string;
    cropMode: string;
    segments: SegmentDraft[];
  }

  const [historyState, setHistoryState] = useState<{
    past: EditorSnapshot[];
    future: EditorSnapshot[];
  }>({ past: [], future: [] });

  const snapshot = (): EditorSnapshot => ({
    name,
    title,
    description,
    aspectRatio,
    cropMode,
    segments,
  });

  const restore = (snap: EditorSnapshot) => {
    setName(snap.name);
    setTitle(snap.title);
    setDescription(snap.description);
    setAspectRatio(snap.aspectRatio);
    setCropMode(snap.cropMode);
    setSegments(snap.segments);
  };

  // Called from event handlers (focus, drag start, discrete actions), so a
  // whole gesture is one undo step rather than one per keystroke.
  const pushHistory = () => {
    setHistoryState((current) => ({
      past: [...current.past, snapshot()].slice(-50),
      future: [],
    }));
  };

  const undo = () => {
    const previous = historyState.past[historyState.past.length - 1];
    if (!previous) return;
    setHistoryState({
      past: historyState.past.slice(0, -1),
      future: [...historyState.future, snapshot()],
    });
    restore(previous);
  };

  const redo = () => {
    const next = historyState.future[historyState.future.length - 1];
    if (!next) return;
    setHistoryState({
      past: [...historyState.past, snapshot()],
      future: historyState.future.slice(0, -1),
    });
    restore(next);
  };

  const canUndo = historyState.past.length > 0;
  const canRedo = historyState.future.length > 0;

  const pushToast = useAppStore((state) => state.pushToast);
  const [captions, setCaptions] = useState<SubtitleRecord | null>(null);
  const [captionText, setCaptionText] = useState("");
  const [captionBusy, setCaptionBusy] = useState(false);
  const [captionStyle, setCaptionStyle] = useState("clean");

  // Text-based editing: transcript segments overlapping the clip can be cut
  // out of it, which is the same edit as dragging the segment handles.
  const [transcript, setTranscript] = useState<TranscriptRecord | null>(null);
  const [transcriptState, setTranscriptState] = useState<"loading" | "ready">(
    clip.mediaId ? "loading" : "ready",
  );
  const [cutSelection, setCutSelection] = useState<Record<number, boolean>>({});

  // Waveform peaks come from the audio transcription already extracted.
  const [waveform, setWaveform] = useState<number[] | null>(null);
  const [waveformError, setWaveformError] = useState<string | null>(null);
  const [framing, setFraming] = useState(false);

  useEffect(() => {
    const mediaId = clip.mediaId;
    if (!mediaId) return;
    let active = true;
    api.getTranscript(mediaId).then(
      (record) => {
        if (!active) return;
        setTranscript(record);
        setTranscriptState("ready");
      },
      () => {
        if (active) setTranscriptState("ready");
      },
    );
    api.getWaveform(mediaId, 1200).then(
      (peaks) => {
        if (active) setWaveform(peaks);
      },
      (error: unknown) => {
        if (active) setWaveformError(toApiError(error).message);
      },
    );
    return () => {
      active = false;
    };
  }, [clip.mediaId]);

  // Load saved captions for this clip without setting state synchronously.
  useEffect(() => {
    let active = true;
    api.getClipCaptions(clip.id).then(
      (record) => {
        if (!active || !record) return;
        setCaptions(record);
        setCaptionText(record.content);
        setCaptionStyle(captionPreset(record.styleJson));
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
        // A newly generated caption row starts with the previous style; apply
        // the one the user picked in this session.
        if (captionStyle !== "clean") {
          const styled = await api.setClipCaptionStyle(clip.id, captionStyle);
          setCaptions(styled);
        }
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

  // Transcript segments that overlap the clip right now.
  const cuttable = (transcript?.segments ?? []).filter((segment) =>
    validSegments.some(
      (clipSegment) =>
        segment.endMs > clipSegment.startMs && segment.startMs < clipSegment.endMs,
    ),
  );
  const hasCutSelection = Object.values(cutSelection).some(Boolean);

  /**
   * Subtract the selected speech ranges from the clip's segments. This is the
   * text equivalent of trimming the timeline: a cut in the middle splits one
   * segment into two, and pieces shorter than 300 ms are dropped.
   */
  const removeSelectedRanges = () => {
    const cuts = cuttable
      .filter((_, index) => cutSelection[index])
      .map((segment) => ({ startMs: segment.startMs, endMs: segment.endMs }));
    if (cuts.length === 0) return;

    const MIN_PIECE_MS = 300;
    const next: SegmentDraft[] = [];
    for (const segment of validSegments) {
      let pieces = [{ start: segment.startMs, end: segment.endMs }];
      for (const cut of cuts) {
        pieces = pieces.flatMap((piece) => {
          const overlapStart = Math.max(piece.start, cut.startMs);
          const overlapEnd = Math.min(piece.end, cut.endMs);
          if (overlapEnd <= overlapStart) return [piece];
          const kept: Array<{ start: number; end: number }> = [];
          if (overlapStart - piece.start >= MIN_PIECE_MS) {
            kept.push({ start: piece.start, end: overlapStart });
          }
          if (piece.end - overlapEnd >= MIN_PIECE_MS) {
            kept.push({ start: overlapEnd, end: piece.end });
          }
          return kept;
        });
      }
      for (const piece of pieces) {
        next.push({ start: toSeconds(piece.start), end: toSeconds(piece.end) });
      }
    }

    if (next.length === 0) {
      setError("Those cuts would remove the entire clip. Select fewer ranges.");
      return;
    }
    pushHistory();
    setError(null);
    setSegments(next);
    setCutSelection({});
  };

  const updateSegment = (index: number, key: keyof SegmentDraft, value: string) =>
    setSegments((current) =>
      current.map((segment, position) =>
        position === index ? { ...segment, [key]: value } : segment,
      ),
    );

  const addSegment = () => {
    setError(null);
    const now = playerTimeMs();
    pushHistory();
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

  const removeSegment = (index: number) => {
    pushHistory();
    setSegments((current) => current.filter((_, position) => position !== index));
  };

  /** Ask the engine to track the subject; it stores the plan and sets smart crop. */
  const planFraming = async () => {
    setFraming(true);
    try {
      const updated = await api.planClipReframe(clip.id);
      setCropMode(updated.cropMode);
      pushToast({
        kind: "success",
        title: "Subject tracking saved",
        detail:
          "Exports now follow the speaker. Press Save clip to keep your other edits.",
      });
    } catch (framingError) {
      pushToast({
        kind: "error",
        title: "Could not track the subject",
        detail: toApiError(framingError).message,
      });
    } finally {
      setFraming(false);
    }
  };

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

  // Editor-local shortcuts: undo, redo and save.
  useEffect(() => {
    const handleKey = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
      const key = event.key.toLowerCase();
      if (key === "z" && !event.shiftKey) {
        event.preventDefault();
        undo();
      } else if (key === "y" || (key === "z" && event.shiftKey)) {
        event.preventDefault();
        redo();
      } else if (key === "s") {
        event.preventDefault();
        void save();
      }
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  });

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
        <div className="editor-history">
          <Button
            size="sm"
            variant="ghost"
            icon={<Undo2 size={13} />}
            disabled={!canUndo}
            onClick={undo}
          >
            Undo
          </Button>
          <Button
            size="sm"
            variant="ghost"
            icon={<Redo2 size={13} />}
            disabled={!canRedo}
            onClick={redo}
          >
            Redo
          </Button>
          <span className="editor-history__hint">Ctrl+Z / Ctrl+Y</span>
        </div>
        <label className="field">
          <span className="field__label">Name</span>
          <input
            className="input"
            value={name}
            maxLength={120}
            onFocus={pushHistory}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <label className="field">
          <span className="field__label">Title</span>
          <input
            className="input"
            value={title}
            maxLength={200}
            onFocus={pushHistory}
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
            onFocus={pushHistory}
            onChange={(event) => setDescription(event.target.value)}
          />
        </label>

        <div className="field-row">
          <label className="field">
            <span className="field__label">Aspect ratio</span>
            <select
              className="input"
              value={aspectRatio}
              onChange={(event) => {
                pushHistory();
                setAspectRatio(event.target.value);
              }}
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
              onChange={(event) => {
                pushHistory();
                setCropMode(event.target.value);
              }}
            >
              {cropModes.map((mode) => (
                <option key={mode} value={mode}>
                  {mode}
                </option>
              ))}
            </select>
          </label>
          <div className="field">
            <span className="field__label">Vertical reframe</span>
            <Button
              size="sm"
              variant="secondary"
              icon={<Focus size={14} />}
              loading={framing}
              onClick={() => void planFraming()}
            >
              Track the subject
            </Button>
          </div>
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

          {waveform && durationMs ? (
            <Waveform
              peaks={waveform}
              durationMs={durationMs}
              segments={parsed}
              onDragStart={pushHistory}
              onChange={(index, startMs, endMs) => {
                updateSegment(index, "start", toSeconds(startMs));
                updateSegment(index, "end", toSeconds(endMs));
              }}
            />
          ) : waveformError ? (
            <p className="segment-editor__hint">{waveformError}</p>
          ) : null}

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
                  onFocus={pushHistory}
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
                  onFocus={pushHistory}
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
            <span className="field__label">Edit from transcript</span>
            {cuttable.length > 0 ? (
              <span className="segment-editor__hint">
                {cuttable.length} overlapping segment
                {cuttable.length === 1 ? "" : "s"}
              </span>
            ) : null}
          </div>

          {transcriptState === "loading" ? (
            <p className="segment-editor__hint">Loading the transcript…</p>
          ) : !transcript ? (
            <p className="segment-editor__hint">
              No transcript yet. Transcribe the file to edit the clip by text.
            </p>
          ) : cuttable.length === 0 ? (
            <p className="segment-editor__hint">
              No speech overlaps these segments.
            </p>
          ) : (
            <>
              <ul className="cut-list">
                {cuttable.map((segment, index) => (
                  <li key={segment.seq}>
                    <label className="cut-row">
                      <input
                        type="checkbox"
                        checked={Boolean(cutSelection[index])}
                        onChange={(event) =>
                          setCutSelection((current) => ({
                            ...current,
                            [index]: event.target.checked,
                          }))
                        }
                      />
                      <span className="cut-row__time">
                        {formatDuration(segment.startMs)}
                      </span>
                      <span className="cut-row__text">{segment.text}</span>
                    </label>
                  </li>
                ))}
              </ul>
              <Button
                size="sm"
                variant="secondary"
                icon={<Scissors size={13} />}
                disabled={!hasCutSelection}
                onClick={removeSelectedRanges}
              >
                Remove selected from clip
              </Button>
            </>
          )}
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

          <label className="field">
            <span className="field__label">Caption style (burned into the export)</span>
            <select
              className="input"
              value={captionStyle}
              onChange={(event) => {
                const next = event.target.value;
                setCaptionStyle(next);
                if (captions) {
                  api.setClipCaptionStyle(clip.id, next).then(
                    (saved) => setCaptions(saved),
                    (styleError: unknown) =>
                      pushToast({
                        kind: "error",
                        title: "Could not save the caption style",
                        detail: toApiError(styleError).message,
                      }),
                  );
                }
              }}
            >
              {CAPTION_STYLES.map((style) => (
                <option key={style.id} value={style.id}>
                  {style.label}
                </option>
              ))}
            </select>
          </label>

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
            edited timeline and burned into exports. Styled presets use the
            word timings from the speech model; older transcripts fall back to
            plain subtitles. You can edit the SRT text before saving; invalid
            timing is rejected.
          </p>
        </div>

        {error ? <p className="notice notice--error notice--inline">{error}</p> : null}
      </div>
    </Modal>
  );
}
