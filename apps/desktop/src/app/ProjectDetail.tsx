import { useCallback, useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ArrowLeft,
  Clock,
  Combine,
  Download,
  FileText,
  Film,
  Fingerprint,
  FolderOpen,
  Music,
  Play,
  RefreshCw,
  Scissors,
  Sparkles,
  Square,
  ThumbsDown,
  ThumbsUp,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { api, toApiError } from "../services/api";
import type {
  ClipDetail,
  ExportRecord,
  HighlightRecord,
  FeedbackSummary,
  JobRecord,
  MediaFile,
  PipelineRecord,
  SceneItem,
  TranscriptRecord,
} from "../types";
import {
  formatBytes,
  formatDate,
  formatDuration,
  pluralize,
} from "../utils/format";
import { Button } from "../components/common/Button";
import { Card } from "../components/common/Card";
import { EmptyState } from "../components/common/EmptyState";
import { Modal } from "../components/common/Modal";
import { ClipEditorModal } from "../components/clips/ClipEditorModal";

// Kept in sync with ALLOWED_EXTENSIONS in media/import.rs. FFprobe is still the
// gate: an extension alone never makes a file importable.
const MEDIA_EXTENSIONS = [
  "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts", "mts",
  "3gp", "3g2", "ogv", "f4v", "mxf", "vob", "asf", "rm", "rmvb", "mp3", "m4a", "m4b", "aac",
  "wav", "flac", "ogg", "oga", "opus", "wma", "mka", "aiff", "ac3", "eac3", "dts", "ape", "wv",
];

function resolutionLabel(media: MediaFile): string {
  if (media.width && media.height) {
    return `${media.width} × ${media.height}`;
  }
  return "Audio";
}

interface FingerprintResult {
  sha256: string;
  sizeBytes: number;
  container: string;
}

function parseFingerprint(resultJson: string | null): FingerprintResult | null {
  if (!resultJson) return null;
  try {
    const value = JSON.parse(resultJson) as Partial<FingerprintResult>;
    if (
      typeof value.sha256 === "string" &&
      typeof value.sizeBytes === "number" &&
      typeof value.container === "string"
    ) {
      return {
        sha256: value.sha256,
        sizeBytes: value.sizeBytes,
        container: value.container,
      };
    }
  } catch {
    // Stored results are produced by us, but never trust a string blindly.
  }
  return null;
}

const JOB_STATUS_LABEL: Record<JobRecord["status"], string> = {
  queued: "Queued",
  running: "Running",
  completed: "Completed",
  failed: "Failed",
  cancelled: "Cancelled",
};

const SIGNAL_LABEL: Record<string, string> = {
  speech: "Speech pace",
  audio: "Audio energy",
  lexical: "Wording",
  visual: "Visual cuts",
};

interface ScoreComponent {
  signal: string;
  normalized: number;
  weight: number;
  points: number;
}

interface ScoreBreakdown {
  components: ScoreComponent[];
  missingSignals: string[];
}

/** Stored scores are produced by us, but a database string is still parsed defensively. */
function parseScores(json: string): ScoreBreakdown | null {
  try {
    const value = JSON.parse(json) as {
      components?: unknown;
      missingSignals?: unknown;
    };
    if (!Array.isArray(value.components)) return null;
    const components = value.components.filter(
      (entry): entry is ScoreComponent =>
        typeof entry === "object" &&
        entry !== null &&
        typeof (entry as ScoreComponent).signal === "string" &&
        Number.isFinite((entry as ScoreComponent).normalized) &&
        Number.isFinite((entry as ScoreComponent).weight) &&
        Number.isFinite((entry as ScoreComponent).points),
    );
    const missingSignals = Array.isArray(value.missingSignals)
      ? value.missingSignals.filter(
          (entry): entry is string => typeof entry === "string",
        )
      : [];
    return { components, missingSignals };
  } catch {
    return null;
  }
}

function isActiveJob(job: JobRecord): boolean {
  return job.status === "queued" || job.status === "running";
}

type PanelId =
  | "scan"
  | "transcript"
  | "scenes"
  | "highlights"
  | "clips"
  | "exports"
  | "processing"
  | "queue";

const PIPELINE_STAGES = [
  "transcribe",
  "scenes",
  "highlights",
  "ranking",
  "creating clips",
  "exporting",
  "done",
];

function stageState(
  stage: string,
  record: PipelineRecord,
): "done" | "active" | "pending" | "failed" | "skipped" {
  if (stage === record.stage) {
    if (record.status === "completed") return "done";
    if (record.status === "failed") return "failed";
    if (record.status === "cancelled") return "pending";
    return "active";
  }
  // A stage is only done if the run actually entered it; the LLM stage can be
  // skipped, so index arithmetic alone would lie.
  if ((record.stages ?? []).includes(stage)) return "done";
  // A finished run that never entered a stage skipped it (for example
  // ranking on a file without speech).
  if (record.status === "completed") return "skipped";
  return "pending";
}

function JobStatusView({ job, label }: { job: JobRecord; label: string }) {
  const percent = Math.round(job.progress * 100);
  return (
    <div className="job-status">
      <div className="job-status__row">
        <span className={`job-badge job-badge--${job.status}`}>
          {JOB_STATUS_LABEL[job.status]}
        </span>
        <span className="job-status__stage">
          {job.currentStage ? `${job.currentStage} · ` : ""}
          {isActiveJob(job) ? `${percent}%` : formatDate(job.updatedAt)}
        </span>
      </div>

      {isActiveJob(job) ? (
        <div
          className="progress"
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent}
          aria-label={label}
        >
          <div className="progress__bar" style={{ width: `${percent}%` }} />
        </div>
      ) : null}

      {job.status === "failed" && job.errorMessage ? (
        <p className="job-status__error">{job.errorMessage}</p>
      ) : null}
    </div>
  );
}

function HighlightCard({
  highlight,
  selected,
  onToggle,
  onSeek,
  onCreateClip,
  feedback,
  onFeedback,
}: {
  highlight: HighlightRecord;
  selected: boolean;
  onToggle: (selected: boolean) => void;
  onSeek: (ms: number) => void;
  onCreateClip: (highlight: HighlightRecord) => void;
  feedback: "up" | "down" | null;
  onFeedback: (verdict: "up" | "down") => void;
}) {
  const breakdown = parseScores(highlight.scoresJson);
  const percent = Math.round(
    (highlight.refinedConfidence ?? highlight.confidence) * 100,
  );
  const displayTitle = highlight.refinedTitle ?? highlight.title;

  return (
    <article
      className={`highlight-card ${selected ? "" : "highlight-card--off"}`.trim()}
    >
      <header className="highlight-card__head">
        <label
          className="tile-check"
          title={selected ? "Deselect this highlight" : "Select this highlight"}
        >
          <input
            type="checkbox"
            checked={selected}
            onChange={(event) => onToggle(event.target.checked)}
            aria-label={`Select highlight ${displayTitle}`}
          />
        </label>
        <span className="highlight-card__rank">#{highlight.rank ?? "–"}</span>
        <div className="highlight-card__title">
          <h3 title={displayTitle}>
            {displayTitle}
            {highlight.refinedTitle ? (
              <span className="ai-badge" title="Title and summary written by the local LLM">
                AI
              </span>
            ) : null}
          </h3>
          <p>
            {formatDuration(highlight.startMs)} –{" "}
            {formatDuration(highlight.endMs)} · {highlight.category}
          </p>
        </div>
        <span
          className="highlight-card__score"
          title="Confidence from the signals below"
        >
          {percent}
          <small>%</small>
        </span>
      </header>

      {highlight.refinedSummary ? (
        <p className="highlight-card__summary">{highlight.refinedSummary}</p>
      ) : null}

      {breakdown ? (
        <div className="signal-bars">
          {breakdown.components.map((component) => (
            <div className="signal" key={component.signal}>
              <span className="signal__label">
                {SIGNAL_LABEL[component.signal] ?? component.signal}
              </span>
              <span
                className="signal__track"
                role="img"
                aria-label={`${SIGNAL_LABEL[component.signal] ?? component.signal}: ${Math.round(component.normalized * 100)} percent, weight ${Math.round(component.weight * 100)} percent`}
              >
                <span
                  className="signal__fill"
                  style={{ width: `${Math.round(component.normalized * 100)}%` }}
                />
              </span>
              <span className="signal__value">
                {Math.round(component.normalized * 100)}
              </span>
            </div>
          ))}
        </div>
      ) : null}

      {breakdown && breakdown.missingSignals.length > 0 ? (
        <p className="highlight-card__note">
          Not available for this file:{" "}
          {breakdown.missingSignals
            .map((signal) => SIGNAL_LABEL[signal] ?? signal)
            .join(", ")}
          . Weights are renormalised over the signals that exist.
        </p>
      ) : null}

      <p className="highlight-card__reason">
        {highlight.refinedReason ? (
          <>
            <span className="highlight-card__ai-label">AI take</span>{" "}
            {highlight.refinedReason}
          </>
        ) : null}
        <span className="highlight-card__heuristic">
          Shortlisted: {highlight.reason}
        </span>
      </p>

      <footer className="highlight-card__foot">
        <span className="highlight-card__excerpt" title={highlight.transcriptExcerpt}>
          “{highlight.transcriptExcerpt}”
        </span>
        <Button
          variant={feedback === "up" ? "primary" : "ghost"}
          size="sm"
          aria-label="More like this"
          title="More like this - tunes the next run"
          icon={<ThumbsUp size={13} />}
          onClick={() => onFeedback("up")}
        />
        <Button
          variant={feedback === "down" ? "danger" : "ghost"}
          size="sm"
          aria-label="Less like this"
          title="Less like this - tunes the next run"
          icon={<ThumbsDown size={13} />}
          onClick={() => onFeedback("down")}
        />
        <Button variant="ghost" size="sm" onClick={() => onSeek(highlight.startMs)}>
          Play
        </Button>
        <Button
          variant="secondary"
          size="sm"
          icon={<Scissors size={13} />}
          onClick={() => onCreateClip(highlight)}
        >
          Clip
        </Button>
      </footer>
    </article>
  );
}

function TranscriptView({
  transcript,
  state,
  error,
  onSeek,
}: {
  transcript: TranscriptRecord | null;
  state: "idle" | "loading" | "ready" | "error";
  error: string | null;
  onSeek: (ms: number) => void;
}) {
  if (state === "loading") {
    return <p className="job-panel__hint">Loading transcript…</p>;
  }
  if (error) {
    return <p className="job-status__error">{error}</p>;
  }
  if (!transcript) {
    return (
      <p className="job-panel__hint">
        No transcript yet. Transcribe this file to see timestamped text.
      </p>
    );
  }
  if (transcript.segments.length === 0) {
    return (
      <p className="job-panel__hint">
        No speech was detected. The model heard nothing it could transcribe.
      </p>
    );
  }

  return (
    <div className="transcript">
      <div className="transcript__meta">
        <span>{transcript.language?.toUpperCase() ?? "Unknown language"}</span>
        <span>
          {transcript.segments.length} segments · {transcript.modelName}
        </span>
      </div>
      <ol className="transcript__list">
        {transcript.segments.map((segment) => (
          <li key={segment.seq}>
            <button
              type="button"
              className="transcript__segment"
              onClick={() => onSeek(segment.startMs)}
              title="Play from this segment"
            >
              <span className="transcript__time">
                {formatDuration(segment.startMs)}
              </span>
              <span>{segment.text}</span>
            </button>
          </li>
        ))}
      </ol>
    </div>
  );
}

function MediaPreview({
  media,
  onCreatePreview,
  previewBusy,
}: {
  media: MediaFile;
  onCreatePreview: () => void;
  previewBusy: boolean;
}) {
  const [playbackError, setPlaybackError] = useState<string | null>(null);
  // A converted proxy is only for playback; the original is analysed/exported.
  const source = convertFileSrc(media.previewPath ?? media.path);
  const poster = media.thumbnailPath
    ? convertFileSrc(media.thumbnailPath)
    : undefined;

  if (!media.fileExists) {
    return (
      <div className="stage-notice">
        <AlertTriangle size={20} />
        <div>
          <strong>The source file is missing</strong>
          <p>
            Shortcut cannot find <code>{media.path}</code>. Move the file back,
            or remove it from the project and import it from its new location.
          </p>
        </div>
      </div>
    );
  }

  if (!media.previewSupported) {
    return (
      <div className="stage-notice">
        <AlertTriangle size={20} />
        <div>
          <strong>Preview is not available for this file yet</strong>
          <p>{media.previewNote}</p>
          <p>
            Shortcut can build a playable copy for the player. The original is
            still what gets analysed and exported.
          </p>
          <Button
            size="sm"
            variant="secondary"
            icon={<Download size={13} />}
            loading={previewBusy}
            onClick={onCreatePreview}
          >
            Create preview
          </Button>
        </div>
      </div>
    );
  }

  if (playbackError) {
    return (
      <div className="stage-notice stage-notice--error">
        <AlertTriangle size={20} />
        <div>
          <strong>The embedded player could not open this file</strong>
          <p>{playbackError}</p>
        </div>
      </div>
    );
  }

  if (!media.videoCodec && !media.width) {
    return (
      <div className="audio-stage">
        <div className="audio-stage__art" aria-hidden="true">
          <Music size={40} />
        </div>
        <audio
          controls
          preload="metadata"
          src={source}
          onError={() =>
            setPlaybackError(
              "The audio codec is not supported by the embedded player.",
            )
          }
        />
      </div>
    );
  }

  return (
    <video
      key={media.id}
      className="player__video"
      controls
      preload="metadata"
      playsInline
      src={source}
      poster={poster}
      onError={() =>
        setPlaybackError(
          "The file may use a codec or container the embedded player cannot decode.",
        )
      }
    />
  );
}

/**
 * Translucent overlay that plays one scene straight from the source file.
 * Playback starts at the scene's first frame and pauses on its last one, so no
 * clip has to be rendered just to preview a boundary.
 */
function ScenePreviewModal({
  scene,
  media,
  onClose,
}: {
  scene: SceneItem;
  media: MediaFile;
  onClose: () => void;
}) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const source = convertFileSrc(media.previewPath ?? media.path);
  const startSeconds = scene.startMs / 1000;
  const endSeconds = scene.endMs / 1000;

  const beginAtScene = useCallback(() => {
    const player = videoRef.current;
    if (!player) return;
    player.currentTime = startSeconds;
    void player.play().catch(() => {
      // Autoplay can be refused; the controls still allow manual play.
    });
  }, [startSeconds]);

  // A cached asset can deliver its metadata before this component mounts, in
  // which case onLoadedMetadata never fires. Seek immediately in that case.
  useEffect(() => {
    const player = videoRef.current;
    if (player && player.readyState >= 1) beginAtScene();
  }, [beginAtScene]);

  const stopAtEnd = () => {
    const player = videoRef.current;
    if (!player) return;
    const end = Math.min(endSeconds, player.duration || endSeconds);
    if (player.currentTime >= end) player.pause();
  };

  useEffect(() => {
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    document.addEventListener("keydown", handleKey);
    return () => document.removeEventListener("keydown", handleKey);
  }, [onClose]);

  return (
    <div
      className="preview-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="preview"
        role="dialog"
        aria-modal="true"
        aria-label={`Scene preview ${formatDuration(scene.startMs)}`}
      >
        <header className="preview__head">
          <div>
            <strong>Scene preview</strong>
            <span>
              {formatDuration(scene.startMs)} – {formatDuration(scene.endMs)}
            </span>
          </div>
          <Button
            variant="ghost"
            size="sm"
            icon={<X size={16} />}
            aria-label="Close preview"
            onClick={onClose}
          />
        </header>
        <div className="preview__stage">
          <video
            ref={videoRef}
            className="preview__video"
            src={source}
            controls
            playsInline
            preload="auto"
            onLoadedMetadata={beginAtScene}
            onTimeUpdate={stopAtEnd}
          />
        </div>
        {scene.filmstripPath ? (
          <img
            className="preview__filmstrip"
            src={convertFileSrc(scene.filmstripPath)}
            alt="Three frames sampled from this scene"
          />
        ) : null}
        <footer className="preview__foot">
          <span title={media.fileName}>{media.fileName}</span>
          <Button size="sm" variant="secondary" onClick={onClose}>
            Close
          </Button>
        </footer>
      </div>
    </div>
  );
}

/**
 * Preview a clip's edited timeline by playing its source segments back to
 * back. No render is produced: the video seeks to each segment's start and
 * advances when the segment ends.
 */
function ClipPreviewModal({
  clip,
  media,
  onClose,
}: {
  clip: ClipDetail;
  media: MediaFile;
  onClose: () => void;
}) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const [index, setIndex] = useState(0);
  const segments = clip.segments;
  const segment = segments[index] ?? null;
  const source = convertFileSrc(media.previewPath ?? media.path);

  const beginSegment = useCallback(() => {
    const player = videoRef.current;
    if (!player || !segment) return;
    player.currentTime = segment.startMs / 1000;
    void player.play().catch(() => {
      // Autoplay can be refused; the controls still allow manual play.
    });
  }, [segment]);

  // Metadata may already be available when a segment starts.
  useEffect(() => {
    const player = videoRef.current;
    if (player && player.readyState >= 1) beginSegment();
  }, [beginSegment]);

  const handleTime = () => {
    const player = videoRef.current;
    if (!player || !segment) return;
    if (player.currentTime < segment.endMs / 1000) return;
    if (index + 1 < segments.length) {
      setIndex(index + 1);
    } else {
      player.pause();
    }
  };

  useEffect(() => {
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    document.addEventListener("keydown", handleKey);
    return () => document.removeEventListener("keydown", handleKey);
  }, [onClose]);

  return (
    <div
      className="preview-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="preview"
        role="dialog"
        aria-modal="true"
        aria-label={`Clip preview ${clip.name}`}
      >
        <header className="preview__head">
          <div>
            <strong>{clip.name}</strong>
            <span>
              Segment {segments.length === 0 ? 0 : index + 1} of {segments.length}
              {segment
                ? ` · ${formatDuration(segment.startMs)} – ${formatDuration(segment.endMs)}`
                : ""}
            </span>
          </div>
          <Button
            variant="ghost"
            size="sm"
            icon={<X size={16} />}
            aria-label="Close preview"
            onClick={onClose}
          />
        </header>
        <div className="preview__stage">
          {segments.length === 0 ? (
            <p className="preview__empty">This clip has no segments to preview.</p>
          ) : (
            <video
              ref={videoRef}
              key={index}
              className="preview__video"
              src={source}
              controls
              playsInline
              preload="auto"
              onLoadedMetadata={beginSegment}
              onTimeUpdate={handleTime}
            />
          )}
        </div>
        <footer className="preview__foot">
          <span title={media.fileName}>{media.fileName}</span>
          <Button size="sm" variant="secondary" onClick={onClose}>
            Close
          </Button>
        </footer>
      </div>
    </div>
  );
}

export function ProjectDetail() {
  const activeProjectId = useAppStore((state) => state.activeProjectId);
  const projects = useAppStore((state) => state.projects);
  const media = useAppStore((state) => state.media);
  const mediaState = useAppStore((state) => state.mediaState);
  const mediaError = useAppStore((state) => state.mediaError);
  const importing = useAppStore((state) => state.importing);
  const importingFileName = useAppStore((state) => state.importingFileName);
  const closeProject = useAppStore((state) => state.closeProject);
  const loadMedia = useAppStore((state) => state.loadMedia);
  const importMedia = useAppStore((state) => state.importMedia);
  const removeMedia = useAppStore((state) => state.removeMedia);
  const jobs = useAppStore((state) => state.jobs);
  const startJob = useAppStore((state) => state.startJob);
  const cancelJob = useAppStore((state) => state.cancelJob);
  const applyJobUpdate = useAppStore((state) => state.applyJobUpdate);
  const transcriptionStatus = useAppStore((state) => state.transcriptionStatus);
  const transcript = useAppStore((state) => state.transcript);
  const transcriptState = useAppStore((state) => state.transcriptState);
  const transcriptError = useAppStore((state) => state.transcriptError);
  const loadTranscriptionStatus = useAppStore(
    (state) => state.loadTranscriptionStatus,
  );
  const loadTranscript = useAppStore((state) => state.loadTranscript);
  const scenes = useAppStore((state) => state.scenes);
  const scenesState = useAppStore((state) => state.scenesState);
  const scenesError = useAppStore((state) => state.scenesError);
  const loadScenes = useAppStore((state) => state.loadScenes);
  const highlights = useAppStore((state) => state.highlights);
  const highlightsState = useAppStore((state) => state.highlightsState);
  const highlightsError = useAppStore((state) => state.highlightsError);
  const loadHighlights = useAppStore((state) => state.loadHighlights);
  const clips = useAppStore((state) => state.clips);
  const clipsState = useAppStore((state) => state.clipsState);
  const clipsError = useAppStore((state) => state.clipsError);
  const clipOptions = useAppStore((state) => state.clipOptions);
  const loadClips = useAppStore((state) => state.loadClips);
  const createClipFromHighlight = useAppStore(
    (state) => state.createClipFromHighlight,
  );
  const updateClip = useAppStore((state) => state.updateClip);
  const deleteClip = useAppStore((state) => state.deleteClip);
  const pipelines = useAppStore((state) => state.pipelines);
  const pipelinesError = useAppStore((state) => state.pipelinesError);
  const startPipeline = useAppStore((state) => state.startPipeline);
  const cancelPipeline = useAppStore((state) => state.cancelPipeline);
  const applyPipelineUpdate = useAppStore((state) => state.applyPipelineUpdate);
  const exports = useAppStore((state) => state.exports);
  const exportsState = useAppStore((state) => state.exportsState);
  const exportsError = useAppStore((state) => state.exportsError);
  const startExport = useAppStore((state) => state.startExport);
  const cancelExport = useAppStore((state) => state.cancelExport);
  const revealExport = useAppStore((state) => state.revealExport);
  const applyExportUpdate = useAppStore((state) => state.applyExportUpdate);
  const revealProject = useAppStore((state) => state.revealProject);
  const pushToast = useAppStore((state) => state.pushToast);

  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [pendingRemove, setPendingRemove] = useState<MediaFile | null>(null);
  const [editingClip, setEditingClip] = useState<ClipDetail | null>(null);
  const [previewScene, setPreviewScene] = useState<SceneItem | null>(null);
  const [previewClip, setPreviewClip] = useState<ClipDetail | null>(null);
  const [panel, setPanel] = useState<PanelId>("transcript");
  const [feedback, setFeedback] = useState<Record<string, "up" | "down">>({});
  const [feedbackSummary, setFeedbackSummary] = useState<FeedbackSummary | null>(
    null,
  );
  // Selections are UI-only and default to on: a missing entry means selected.
  const [sceneSelection, setSceneSelection] = useState<Record<string, boolean>>({});
  const [highlightSelection, setHighlightSelection] = useState<Record<string, boolean>>({});
  const [bulkBusy, setBulkBusy] = useState<"scenes" | "highlights" | null>(null);
  const [previewBusy, setPreviewBusy] = useState(false);
  const viewerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    void loadTranscriptionStatus();
  }, [loadTranscriptionStatus]);

  // Job updates come from the Rust job manager, which persists every state
  // change before emitting it. Export updates follow the same rule.
  useEffect(() => {
    let unlistenJobs: (() => void) | undefined;
    let unlistenExports: (() => void) | undefined;
    let unlistenPipelines: (() => void) | undefined;
    let unlistenModels: (() => void) | undefined;
    let disposed = false;
    void listen<JobRecord>("job://updated", (event) => {
      applyJobUpdate(event.payload);
    }).then((stop) => {
      if (disposed) stop();
      else unlistenJobs = stop;
    });
    void listen<ExportRecord>("export://updated", (event) => {
      applyExportUpdate(event.payload);
    }).then((stop) => {
      if (disposed) stop();
      else unlistenExports = stop;
    });
    void listen<PipelineRecord>("pipeline://updated", (event) => {
      applyPipelineUpdate(event.payload);
    }).then((stop) => {
      if (disposed) stop();
      else unlistenPipelines = stop;
    });
    // A model finishing installation enables transcription without a restart.
    void listen("model://updated", () => {
      void loadTranscriptionStatus();
    }).then((stop) => {
      if (disposed) stop();
      else unlistenModels = stop;
    });
    return () => {
      disposed = true;
      unlistenJobs?.();
      unlistenExports?.();
      unlistenPipelines?.();
      unlistenModels?.();
    };
  }, [applyJobUpdate, applyExportUpdate, applyPipelineUpdate, loadTranscriptionStatus]);

  const project = projects.find((item) => item.id === activeProjectId) ?? null;
  const selected =
    media.find((item) => item.id === selectedId) ?? media[0] ?? null;

  const selectedJobs = selected
    ? jobs.filter((job) => job.mediaId === selected.id)
    : [];
  // Project-wide queue: the engine runs one job at a time, so everything
  // queued or running is shown together with its real progress.
  const activeJobList = jobs.filter(isActiveJob);
  const recentJobList = jobs.filter((job) => !isActiveJob(job)).slice(0, 5);
  const fingerprintJob =
    selectedJobs.find((job) => job.jobType === "media_fingerprint") ?? null;
  const transcribeJob =
    selectedJobs.find((job) => job.jobType === "transcribe") ?? null;
  const sceneJob =
    selectedJobs.find((job) => job.jobType === "detect_scenes") ?? null;
  const highlightJob =
    selectedJobs.find((job) => job.jobType === "detect_highlights") ?? null;
  const activeFingerprint =
    fingerprintJob && isActiveJob(fingerprintJob) ? fingerprintJob : null;
  const activeTranscribe =
    transcribeJob && isActiveJob(transcribeJob) ? transcribeJob : null;
  const activeSceneJob =
    sceneJob && isActiveJob(sceneJob) ? sceneJob : null;
  const activeHighlightJob =
    highlightJob && isActiveJob(highlightJob) ? highlightJob : null;

  const latestPipeline =
    pipelines.find(
      (entry) => selected && entry.mediaId === selected.id,
    ) ?? null;
  const activePipeline =
    latestPipeline && latestPipeline.status === "running" ? latestPipeline : null;
  // What stops "Run everything" from starting, phrased as the next thing to do.
  const runBlocker = !selected
    ? "Select a media file first."
    : transcriptionStatus && !transcriptionStatus.available
      ? `${transcriptionStatus.reason ?? "Install a speech model in Settings → Models."}`
      : null;
  const fingerprint =
    fingerprintJob?.status === "completed"
      ? parseFingerprint(fingerprintJob.resultJson)
      : null;

  // Load the saved transcript, scenes and highlights when media changes.
  useEffect(() => {
    if (!selected?.id) return;
    void loadTranscript(selected.id);
    void loadScenes(selected.id);
    void loadHighlights(selected.id);
  }, [selected?.id, loadTranscript, loadScenes, loadHighlights]);

  // Feedback tuning is per project; read it when a project opens.
  useEffect(() => {
    if (!activeProjectId) return;
    let active = true;
    api.getHighlightFeedback(activeProjectId).then(
      (summary) => {
        if (active) setFeedbackSummary(summary);
      },
      () => {
        // Feedback is optional; the panel works without it.
      },
    );
    return () => {
      active = false;
    };
  }, [activeProjectId]);

  // A different file has different scenes and highlights: clear UI-only state.
  // Adjusting state during render (rather than in an effect) is the documented
  // React pattern for resetting state when a prop changes, and avoids an extra
  // render pass with stale selections. The id is normalised to null first:
  // comparing `undefined` with `null` would never be equal and loop forever.
  const selectedMediaId = selected?.id ?? null;
  const [selectionMediaId, setSelectionMediaId] = useState<string | null>(null);
  if (selectedMediaId !== selectionMediaId) {
    setSelectionMediaId(selectedMediaId);
    setSceneSelection({});
    setHighlightSelection({});
    setPreviewScene(null);
    setPreviewClip(null);
  }

  const seekTo = (ms: number) => {
    const player =
      viewerRef.current?.querySelector<HTMLMediaElement>("video, audio");
    if (!player) return;
    player.currentTime = ms / 1000;
    void player.play().catch(() => {
      // Autoplay can be refused; the position is still updated.
    });
  };

  const playerTimeMs = (): number | null => {
    const player =
      viewerRef.current?.querySelector<HTMLMediaElement>("video, audio");
    return player ? Math.round(player.currentTime * 1000) : null;
  };

  // Selections default to on: only an explicit `false` deselects an item.
  const sceneIsSelected = (id: string) => sceneSelection[id] !== false;
  const highlightIsSelected = (id: string) => highlightSelection[id] !== false;
  const selectedScenes = scenes.filter((scene) => sceneIsSelected(scene.id));
  const selectedHighlights = highlights.filter((highlight) =>
    highlightIsSelected(highlight.id),
  );
  const allScenesSelected =
    scenes.length > 0 && selectedScenes.length === scenes.length;
  const allHighlightsSelected =
    highlights.length > 0 && selectedHighlights.length === highlights.length;

  const toggleAllScenes = (next: boolean) =>
    setSceneSelection(
      Object.fromEntries(scenes.map((scene) => [scene.id, next])),
    );
  const toggleAllHighlights = (next: boolean) =>
    setHighlightSelection(
      Object.fromEntries(highlights.map((highlight) => [highlight.id, next])),
    );

  const mergeScene = async (firstId: string, secondId: string) => {
    if (!selected) return;
    try {
      await api.mergeScenes(firstId, secondId);
      await loadScenes(selected.id);
    } catch (error) {
      pushToast({
        kind: "error",
        title: "Could not merge the scenes",
        detail: toApiError(error).message,
      });
    }
  };

  const splitSceneAt = async (scene: SceneItem) => {
    if (!selected) return;
    const position = playerTimeMs();
    // Split where the user is looking, or in the middle if the player is out.
    const at =
      position !== null && position > scene.startMs && position < scene.endMs
        ? position
        : Math.round((scene.startMs + scene.endMs) / 2);
    try {
      await api.splitScene(scene.id, at);
      await loadScenes(selected.id);
    } catch (error) {
      pushToast({
        kind: "error",
        title: "Could not split the scene",
        detail: toApiError(error).message,
      });
    }
  };

  const createClipsFromSelection = async (kind: "scenes" | "highlights") => {
    if (!project || !selected) return;
    const ranges =
      kind === "scenes"
        ? selectedScenes.map((scene, index) => ({
            startMs: scene.startMs,
            endMs: scene.endMs,
            name: `Scene ${index + 1} · ${formatDuration(scene.startMs)}`,
            title: `Scene ${index + 1}`,
            description: `Scene from ${formatDuration(scene.startMs)} to ${formatDuration(scene.endMs)}`,
          }))
        : selectedHighlights.map((highlight) => ({
            startMs: highlight.startMs,
            endMs: highlight.endMs,
            name: highlight.refinedTitle ?? highlight.title,
            title: highlight.refinedTitle ?? highlight.title,
            description: highlight.reason,
          }));
    if (ranges.length === 0) return;

    setBulkBusy(kind);
    let created = 0;
    try {
      for (const range of ranges) {
        await api.createClip({
          projectId: project.id,
          mediaId: selected.id,
          name: range.name,
          title: range.title,
          description: range.description,
          startMs: range.startMs,
          endMs: range.endMs,
        });
        created += 1;
      }
      pushToast({
        kind: "success",
        title: `${created} clip${created === 1 ? "" : "s"} created`,
        detail: "They reference the source ranges; nothing was copied.",
      });
    } catch (error) {
      pushToast({
        kind: "error",
        title: "Could not create every clip",
        detail: `${created} created. ${toApiError(error).message}`,
      });
    } finally {
      await loadClips(project.id);
      setBulkBusy(null);
    }
  };

  const fetchClip = async (clipId: string): Promise<ClipDetail | null> => {
    try {
      const detail = await api.getClip(clipId);
      if (!Array.isArray(detail.segments)) {
        throw new Error("The clip came back without segments.");
      }
      return detail;
    } catch (error) {
      pushToast({
        kind: "error",
        title: "Could not open the clip",
        detail: toApiError(error).message,
      });
      return null;
    }
  };

  const sendFeedback = async (
    highlight: HighlightRecord,
    verdict: "up" | "down",
  ) => {
    setFeedback((current) => ({ ...current, [highlight.id]: verdict }));
    try {
      const summary = await api.setHighlightFeedback(highlight.id, verdict);
      setFeedbackSummary(summary);
      pushToast({
        kind: "info",
        title: verdict === "up" ? "Noted: more like this" : "Noted: less like this",
        detail: "The next highlight run for this project uses the tuned weights.",
      });
    } catch (error) {
      setFeedback((current) => {
        const next = { ...current };
        delete next[highlight.id];
        return next;
      });
      pushToast({
        kind: "error",
        title: "Could not save the feedback",
        detail: toApiError(error).message,
      });
    }
  };

  const openClip = async (clipId: string) => {
    const detail = await fetchClip(clipId);
    if (detail) setEditingClip(detail);
  };

  const createPreview = async () => {
    if (!selected) return;
    setPreviewBusy(true);
    try {
      await api.createPreview(selected.id);
      await loadMedia();
      pushToast({
        kind: "success",
        title: "Preview ready",
        detail: "The converted copy can be played now.",
      });
    } catch (error) {
      pushToast({
        kind: "error",
        title: "Could not create the preview",
        detail: toApiError(error).message,
      });
    } finally {
      setPreviewBusy(false);
    }
  };

  const openClipPreview = async (clipId: string) => {
    const detail = await fetchClip(clipId);
    if (detail) setPreviewClip(detail);
  };

  const handleImport = async () => {
    try {
      const selection = await open({
        multiple: false,
        directory: false,
        title: "Import video or audio",
        filters: [{ name: "Video and audio", extensions: MEDIA_EXTENSIONS }],
      });

      if (typeof selection !== "string") return;

      const imported = await importMedia(selection);
      if (imported) setSelectedId(imported.id);
    } catch (error) {
      pushToast({
        kind: "error",
        title: "Could not open the file picker",
        detail: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const confirmRemove = async () => {
    const target = pendingRemove;
    setPendingRemove(null);
    if (!target) return;
    await removeMedia(target.id);
  };

  if (!project) {
    return (
      <div className="screen">
        <Card className="empty-card">
          <EmptyState
            icon={<Film size={22} />}
            title="This project is not loaded"
            description="Return to the project library and open it again."
            action={
              <Button icon={<ArrowLeft size={15} />} onClick={closeProject}>
                Back to projects
              </Button>
            }
          />
        </Card>
      </div>
    );
  }

  return (
    <div className="screen project-detail">
      <button type="button" className="back-link" onClick={closeProject}>
        <ArrowLeft size={15} />
        Projects
      </button>

      <header className="detail-header">
        <div className="detail-header__title">
          <div className="detail-header__icon" aria-hidden="true">
            <Film size={22} />
          </div>
          <div>
            <p className="eyebrow">Project</p>
            <h1>{project.name}</h1>
            <p className="screen__subtitle">
              {project.description || "No description yet."}
            </p>
          </div>
        </div>
        <div className="detail-header__actions">
          <Button
            variant="ghost"
            icon={<FolderOpen size={16} />}
            onClick={() => void revealProject(project.id)}
          >
            Folder
          </Button>
          <Button
            variant="primary"
            icon={<Upload size={16} />}
            loading={importing}
            onClick={() => void handleImport()}
          >
            Import media
          </Button>
        </div>
      </header>

      <div className="detail-strip">
        <span>
          {pluralize(media.length || project.mediaCount, "media file")}
        </span>
        <span className="detail-strip__path" title={project.directory}>
          {project.directory}
        </span>
        <span className="detail-strip__note">
          Source files stay in place and are never modified.
        </span>
      </div>

      <section className="run-all" aria-label="Run every analysis step">
        <div className="run-all__info">
          <span className="run-all__title">Run everything</span>
          <span className="run-all__detail">
            {selected
              ? `${selected.fileName} · transcribe, detect scenes, score highlights, rank them, draft clips`
              : "Select a media file to process it end to end."}
          </span>
          {runBlocker ? <span className="run-all__blocker">{runBlocker}</span> : null}
        </div>
        {activePipeline ? (
          <Button
            variant="danger"
            size="md"
            className="run-all__button"
            icon={<Square size={15} />}
            onClick={() => void cancelPipeline(activePipeline.id)}
          >
            Stop
          </Button>
        ) : (
          <Button
            variant="primary"
            size="md"
            className="run-all__button"
            icon={<Play size={16} />}
            disabled={Boolean(runBlocker)}
            title={runBlocker ?? undefined}
            onClick={() => selected && void startPipeline(selected.id)}
          >
            Run everything
          </Button>
        )}
      </section>

      {importing ? (
        <Card className="notice notice--info">
          <div className="notice__row">
            <span className="btn__spinner" aria-hidden="true" />
            <div>
              <strong>Reading {importingFileName}</strong>
              <p>
                Running FFprobe and generating a thumbnail on this computer. Large
                files can take a few seconds.
              </p>
            </div>
          </div>
        </Card>
      ) : null}

      {mediaError ? (
        <Card className="notice notice--error">
          <div>
            <strong>Media could not be loaded</strong>
            <p>{mediaError}</p>
          </div>
          <Button size="sm" onClick={() => void loadMedia()}>
            Retry
          </Button>
        </Card>
      ) : null}

      <div className="detail-layout">
        <aside className="media-library">
          <div className="media-library__head">
            <div>
              <h2>Media</h2>
              <p>{pluralize(media.length, "file")} in this project</p>
            </div>
            <Button
              variant="ghost"
              size="sm"
              aria-label="Refresh media list"
              icon={<RefreshCw size={15} />}
              loading={mediaState === "loading"}
              onClick={() => void loadMedia()}
            />
          </div>

          {mediaState === "loading" && media.length === 0 ? (
            <div className="media-library__loading">
              <div className="skeleton skeleton--row" />
              <div className="skeleton skeleton--row" />
              <div className="skeleton skeleton--row" />
            </div>
          ) : media.length === 0 ? (
            <div className="media-library__empty">
              <EmptyState
                icon={<Upload size={20} />}
                title="No media yet"
                description="Import a recording to read its real metadata and generate a thumbnail."
                action={
                  <Button
                    variant="primary"
                    size="sm"
                    icon={<Upload size={15} />}
                    loading={importing}
                    onClick={() => void handleImport()}
                  >
                    Import media
                  </Button>
                }
              />
            </div>
          ) : (
            <ul className="media-list">
              {media.map((item) => {
                const active = selected?.id === item.id;
                return (
                  <li key={item.id}>
                    <button
                      type="button"
                      className={`media-row ${active ? "media-row--active" : ""}`}
                      onClick={() => setSelectedId(item.id)}
                      aria-current={active ? "true" : undefined}
                    >
                      <span className="media-row__thumb" aria-hidden="true">
                        {item.thumbnailPath ? (
                          <img
                            src={convertFileSrc(item.thumbnailPath)}
                            alt=""
                            loading="lazy"
                          />
                        ) : (
                          <Music size={18} />
                        )}
                      </span>
                      <span className="media-row__text">
                        <strong title={item.fileName}>{item.fileName}</strong>
                        <span>
                          {formatDuration(item.durationMs)} ·{" "}
                          {resolutionLabel(item)}
                          {!item.fileExists ? " · missing" : ""}
                          {!item.previewSupported ? " · no preview" : ""}
                        </span>
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}

          {media.length > 0 ? (
            <Button
              variant="secondary"
              size="sm"
              className="media-library__add"
              icon={<Upload size={15} />}
              loading={importing}
              onClick={() => void handleImport()}
            >
              Add another file
            </Button>
          ) : null}

          {media.length > 0 ? (
            <dl className="media-library__stats" aria-label="Project media totals">
              <div>
                <dt>Files</dt>
                <dd>{media.length}</dd>
              </div>
              <div>
                <dt>Duration</dt>
                <dd>
                  {formatDuration(
                    media.reduce((total, item) => total + (item.durationMs ?? 0), 0),
                  )}
                </dd>
              </div>
              <div>
                <dt>Size</dt>
                <dd>
                  {formatBytes(
                    media.reduce((total, item) => total + item.sizeBytes, 0),
                  )}
                </dd>
              </div>
            </dl>
          ) : null}
        </aside>

        <section className="media-stage">
          {selected ? (
            <>
              <div className="media-stage__viewer" ref={viewerRef}>
                <MediaPreview
                  key={selected.id}
                  media={selected}
                  onCreatePreview={() => void createPreview()}
                  previewBusy={previewBusy}
                />
              </div>

              <div className="media-stage__info" data-active-panel={panel}>
                <div className="media-stage__heading">
                  <div>
                    <h2 title={selected.fileName}>{selected.fileName}</h2>
                    <p>
                      {formatDuration(selected.durationMs)} ·{" "}
                      {resolutionLabel(selected)}
                      {selected.previewPath ? " · converted preview" : ""}
                    </p>
                  </div>
                  <Button
                    variant="danger"
                    size="sm"
                    icon={<Trash2 size={15} />}
                    onClick={() => setPendingRemove(selected)}
                  >
                    Remove
                  </Button>
                </div>

                <dl className="detail-list detail-list--tight">
                  <div>
                    <dt>Duration</dt>
                    <dd>{formatDuration(selected.durationMs)}</dd>
                  </div>
                  <div>
                    <dt>Frame rate</dt>
                    <dd>
                      {selected.fps
                        ? `${Number(selected.fps.toFixed(3))} fps`
                        : "—"}
                    </dd>
                  </div>
                  <div>
                    <dt>Video codec</dt>
                    <dd>{selected.videoCodec ?? "Audio only"}</dd>
                  </div>
                  <div>
                    <dt>Audio codec</dt>
                    <dd>{selected.audioCodec ?? "None"}</dd>
                  </div>
                  <div>
                    <dt>Container</dt>
                    <dd>
                      {selected.container
                        ? `.${selected.container}`
                        : "Unknown"}
                    </dd>
                  </div>
                  <div>
                    <dt>Size</dt>
                    <dd>{formatBytes(selected.sizeBytes)}</dd>
                  </div>
                  <div>
                    <dt>Imported</dt>
                    <dd>{formatDate(selected.createdAt)}</dd>
                  </div>
                  <div>
                    <dt>Source</dt>
                    <dd className="detail-list__path" title={selected.path}>
                      <code>{selected.path}</code>
                    </dd>
                  </div>
                </dl>

                <div className="panel-tabs" role="tablist" aria-label="Project analysis">
                  {(
                    [
                      ["transcript", "Transcript"],
                      ["scenes", `Scenes${scenes.length ? ` · ${scenes.length}` : ""}`],
                      [
                        "highlights",
                        `Highlights${highlights.length ? ` · ${highlights.length}` : ""}`,
                      ],
                      ["clips", `Clips${clips.length ? ` · ${clips.length}` : ""}`],
                      ["exports", `Exports${exports.length ? ` · ${exports.length}` : ""}`],
                      ["processing", "Processing"],
                      ["queue", `Queue${activeJobList.length ? ` · ${activeJobList.length}` : ""}`],
                      ["scan", "Scan"],
                    ] as Array<[PanelId, string]>
                  ).map(([id, label]) => (
                    <button
                      key={id}
                      type="button"
                      role="tab"
                      aria-selected={panel === id}
                      className={`panel-tabs__item ${panel === id ? "is-active" : ""}`.trim()}
                      onClick={() => setPanel(id)}
                    >
                      {label}
                    </button>
                  ))}
                </div>

                <div className="job-panel" data-panel="scan">
                  <div className="job-panel__head">
                    <div>
                      <span className="field__label">Content scan</span>
                      <p>
                        Reads the file once to compute its SHA-256 fingerprint
                        and detect the container. Runs locally and can be
                        cancelled.
                      </p>
                    </div>
                    {activeFingerprint ? (
                      <Button
                        variant="danger"
                        size="sm"
                        icon={<Square size={13} />}
                        onClick={() => void cancelJob(activeFingerprint.id)}
                      >
                        Cancel
                      </Button>
                    ) : (
                      <Button
                        variant="secondary"
                        size="sm"
                        icon={<Fingerprint size={15} />}
                        onClick={() =>
                          void startJob(selected.id, "media_fingerprint")
                        }
                      >
                        Scan
                      </Button>
                    )}
                  </div>

                  {fingerprintJob ? (
                    <JobStatusView job={fingerprintJob} label="Content scan progress" />
                  ) : null}

                  {fingerprint ? (
                    <dl className="job-result">
                      <div>
                        <dt>SHA-256</dt>
                        <dd title={fingerprint.sha256}>
                          <code>{fingerprint.sha256}</code>
                        </dd>
                      </div>
                      <div>
                        <dt>Container</dt>
                        <dd>{fingerprint.container}</dd>
                      </div>
                      <div>
                        <dt>Scanned</dt>
                        <dd>{formatBytes(fingerprint.sizeBytes)}</dd>
                      </div>
                    </dl>
                  ) : null}
                </div>

                <div className="job-panel" data-panel="transcript">
                  <div className="job-panel__head">
                    <div>
                      <span className="field__label">Transcript</span>
                      <p>
                        Extracts the audio, then transcribes it on this computer
                        with the installed Whisper model. Click a segment to
                        play from that moment.
                      </p>
                    </div>
                    {activeTranscribe ? (
                      <Button
                        variant="danger"
                        size="sm"
                        icon={<Square size={13} />}
                        onClick={() => void cancelJob(activeTranscribe.id)}
                      >
                        Cancel
                      </Button>
                    ) : (
                      <Button
                        variant="secondary"
                        size="sm"
                        icon={<FileText size={15} />}
                        disabled={!transcriptionStatus?.available}
                        title={transcriptionStatus?.reason ?? undefined}
                        onClick={() => void startJob(selected.id, "transcribe")}
                      >
                        Transcribe
                      </Button>
                    )}
                  </div>

                  {transcriptionStatus && !transcriptionStatus.available ? (
                    <p className="job-panel__hint">
                      {transcriptionStatus.reason}
                    </p>
                  ) : null}

                  {transcribeJob ? (
                    <JobStatusView
                      job={transcribeJob}
                      label="Transcription progress"
                    />
                  ) : null}

                  <TranscriptView
                    transcript={transcript}
                    state={transcriptState}
                    error={transcriptError}
                    onSeek={seekTo}
                  />
                </div>

                <div className="job-panel" data-panel="scenes">
                  <div className="job-panel__head">
                    <div>
                      <span className="field__label">Scenes</span>
                      <p>
                        Detects visual cuts on this computer and samples one
                        frame per scene. Click a scene to jump to it.
                      </p>
                    </div>
                    {activeSceneJob ? (
                      <Button
                        variant="danger"
                        size="sm"
                        icon={<Square size={13} />}
                        onClick={() => void cancelJob(activeSceneJob.id)}
                      >
                        Cancel
                      </Button>
                    ) : (
                      <Button
                        variant="secondary"
                        size="sm"
                        icon={<Film size={15} />}
                        onClick={() => void startJob(selected.id, "detect_scenes")}
                      >
                        Detect scenes
                      </Button>
                    )}
                  </div>

                  {sceneJob ? (
                    <JobStatusView job={sceneJob} label="Scene detection progress" />
                  ) : null}

                  {scenesError ? (
                    <p className="job-status__error">{scenesError}</p>
                  ) : null}

                  {scenesState === "loading" && scenes.length === 0 ? (
                    <p className="job-panel__hint">Loading scenes…</p>
                  ) : scenes.length === 0 ? (
                    <p className="job-panel__hint">
                      No scenes detected yet. Detection stores real cut
                      boundaries from the decoded video.
                    </p>
                  ) : (
                    <>
                      <p className="job-panel__hint">
                        {scenes.length} scene{scenes.length === 1 ? "" : "s"} ·{" "}
                        {scenes.filter((scene) => scene.thumbnailPath).length}{" "}
                        with sampled frames · click a frame to preview it
                      </p>
                      <div className="scene-strip">
                        {scenes.map((scene, index) => {
                          const isSelected = sceneIsSelected(scene.id);
                          return (
                            <div
                              key={scene.id}
                              className={`scene-card ${isSelected ? "" : "scene-card--off"}`.trim()}
                            >
                              <button
                                type="button"
                                className="scene-card__preview"
                                onClick={() => setPreviewScene(scene)}
                                title={`Preview ${formatDuration(scene.startMs)} – ${formatDuration(scene.endMs)}`}
                              >
                                <span className="scene-card__frame">
                                  {scene.thumbnailPath ? (
                                    <img
                                      src={convertFileSrc(scene.thumbnailPath)}
                                      alt=""
                                      loading="lazy"
                                    />
                                  ) : (
                                    <span className="scene-card__placeholder">
                                      #{index + 1}
                                    </span>
                                  )}
                                  {scene.subjectX !== null &&
                                  (scene.faceConfidence ?? 0) > 0 ? (
                                    <span
                                      className="scene-card__focus"
                                      style={{
                                        left: `${Math.round(scene.subjectX * 100)}%`,
                                      }}
                                      title={`Subject at ${Math.round(scene.subjectX * 100)}% · confidence ${Math.round((scene.faceConfidence ?? 0) * 100)}%`}
                                      aria-hidden="true"
                                    />
                                  ) : null}
                                  {scene.label ? (
                                    <span className="scene-card__label">{scene.label}</span>
                                  ) : null}
                                  <span className="scene-card__play" aria-hidden="true">
                                    <Play size={13} />
                                  </span>
                                </span>
                              </button>
                              <span className="scene-card__foot">
                                <label className="tile-check tile-check--small">
                                  <input
                                    type="checkbox"
                                    checked={isSelected}
                                    onChange={(event) =>
                                      setSceneSelection((current) => ({
                                        ...current,
                                        [scene.id]: event.target.checked,
                                      }))
                                    }
                                    aria-label={`Select scene ${index + 1}`}
                                  />
                                </label>
                                <button
                                  type="button"
                                  className="scene-card__time"
                                  onClick={() => seekTo(scene.startMs)}
                                  title={`Play from ${formatDuration(scene.startMs)}`}
                                >
                                  {formatDuration(scene.startMs)}
                                </button>
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  aria-label="Merge with the next scene"
                                  title="Merge with the next scene"
                                  icon={<Combine size={12} />}
                                  disabled={index === scenes.length - 1}
                                  onClick={() => {
                                    const next = scenes[index + 1];
                                    if (next) void mergeScene(scene.id, next.id);
                                  }}
                                />
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  aria-label="Split at the player (or the middle)"
                                  title="Split at the player (or the middle)"
                                  icon={<Scissors size={12} />}
                                  onClick={() => void splitSceneAt(scene)}
                                />
                              </span>
                            </div>
                          );
                        })}
                      </div>
                      <div className="selection-bar">
                        <label className="tile-check">
                          <input
                            type="checkbox"
                            checked={allScenesSelected}
                            onChange={(event) => toggleAllScenes(event.target.checked)}
                          />
                          <span>Select all</span>
                        </label>
                        <span className="selection-bar__count">
                          {selectedScenes.length} of {scenes.length} selected
                        </span>
                        <Button
                          size="sm"
                          variant="secondary"
                          icon={<Scissors size={13} />}
                          disabled={selectedScenes.length === 0}
                          loading={bulkBusy === "scenes"}
                          onClick={() => void createClipsFromSelection("scenes")}
                        >
                          Create clips from selected
                        </Button>
                      </div>
                    </>
                  )}
                </div>

                <div className="job-panel" data-panel="highlights">
                  <div className="job-panel__head">
                    <div>
                      <span className="field__label">Highlights</span>
                      <p>
                        Scores windows of the transcript with the signals that
                        exist for this file: speech pace, audio energy, wording
                        and scene cuts. Every score shows its reasons.
                      </p>
                    </div>
                    {activeHighlightJob ? (
                      <Button
                        variant="danger"
                        size="sm"
                        icon={<Square size={13} />}
                        onClick={() => void cancelJob(activeHighlightJob.id)}
                      >
                        Cancel
                      </Button>
                    ) : (
                      <Button
                        variant="secondary"
                        size="sm"
                        icon={<Sparkles size={15} />}
                        onClick={() =>
                          void startJob(selected.id, "detect_highlights")
                        }
                      >
                        Find highlights
                      </Button>
                    )}
                  </div>

                  {highlightJob ? (
                    <JobStatusView
                      job={highlightJob}
                      label="Highlight detection progress"
                    />
                  ) : null}

                  {highlightsError ? (
                    <p className="job-status__error">{highlightsError}</p>
                  ) : null}

                  {highlightsState === "loading" && highlights.length === 0 ? (
                    <p className="job-panel__hint">Loading highlights…</p>
                  ) : highlights.length === 0 ? (
                    <p className="job-panel__hint">
                      No highlights yet. Transcription is required first; scene
                      detection is optional and adds the visual signal.
                    </p>
                  ) : (
                    <>
                      <div className="highlight-list">
                        {highlights.map((highlight) => (
                          <HighlightCard
                            key={highlight.id}
                            highlight={highlight}
                            selected={highlightIsSelected(highlight.id)}
                            onToggle={(next) =>
                              setHighlightSelection((current) => ({
                                ...current,
                                [highlight.id]: next,
                              }))
                            }
                            onSeek={seekTo}
                            onCreateClip={(item) =>
                              void createClipFromHighlight(item)
                            }
                            feedback={feedback[highlight.id] ?? null}
                            onFeedback={(verdict) =>
                              void sendFeedback(highlight, verdict)
                            }
                          />
                        ))}
                      </div>
                      {feedbackSummary &&
                      feedbackSummary.up + feedbackSummary.down > 0 ? (
                        <p className="job-panel__hint">
                          Tuned by your feedback ({feedbackSummary.up} up ·{" "}
                          {feedbackSummary.down} down):{" "}
                          {Object.entries(feedbackSummary.weights)
                            .map(
                              ([name, weight]) =>
                                `${name} ${Math.round(weight * 100)}%`,
                            )
                            .join(" · ")}{" "}
                          - the next run uses these weights.
                        </p>
                      ) : null}
                      {highlights.length > 0 &&
                      (!transcript || transcript.segments.length === 0) ? (
                        <p className="job-panel__hint">
                          No speech in this file: these highlights were scored
                          from audio energy and scene changes only.
                        </p>
                      ) : null}
                      <div className="selection-bar">
                        <label className="tile-check">
                          <input
                            type="checkbox"
                            checked={allHighlightsSelected}
                            onChange={(event) =>
                              toggleAllHighlights(event.target.checked)
                            }
                          />
                          <span>Select all</span>
                        </label>
                        <span className="selection-bar__count">
                          {selectedHighlights.length} of {highlights.length} selected
                        </span>
                        <Button
                          size="sm"
                          variant="secondary"
                          icon={<Scissors size={13} />}
                          disabled={selectedHighlights.length === 0}
                          loading={bulkBusy === "highlights"}
                          onClick={() => void createClipsFromSelection("highlights")}
                        >
                          Create clips from selected
                        </Button>
                      </div>
                    </>
                  )}
                </div>

                <div className="job-panel" data-panel="clips">
                  <div className="job-panel__head">
                    <div>
                      <span className="field__label">Clips</span>
                      <p>
                        Non-destructive edits that reference source ranges.
                        Create one from a highlight, then adjust its segments.
                      </p>
                    </div>
                  </div>

                  {clipsError ? (
                    <p className="job-status__error">{clipsError}</p>
                  ) : null}

                  {clipsState === "loading" && clips.length === 0 ? (
                    <p className="job-panel__hint">Loading clips…</p>
                  ) : clips.length === 0 ? (
                    <p className="job-panel__hint">
                      No clips yet. Use “Clip” on a highlight to start one.
                    </p>
                  ) : (
                    <div className="clips-list">
                      {clips.map((clip) => (
                        <div className="clip-row" key={clip.id}>
                          <div className="clip-row__main">
                            <strong title={clip.name}>{clip.name}</strong>
                            <span>
                              {formatDuration(clip.totalDurationMs)} ·{" "}
                              {clip.segmentCount} segment
                              {clip.segmentCount === 1 ? "" : "s"}
                            </span>
                          </div>
                          <span className="clip-row__tag">{clip.aspectRatio}</span>
                          <Button
                            size="sm"
                            variant="ghost"
                            icon={<Play size={13} />}
                            onClick={() => void openClipPreview(clip.id)}
                          >
                            Preview
                          </Button>
                          <Button
                            size="sm"
                            variant="ghost"
                            icon={<Download size={13} />}
                            onClick={() => void startExport(clip.id)}
                          >
                            Export
                          </Button>
                          <Button
                            size="sm"
                            onClick={() => void openClip(clip.id)}
                          >
                            Edit
                          </Button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                <div className="job-panel" data-panel="exports">
                  <div className="job-panel__head">
                    <div>
                      <span className="field__label">Exports</span>
                      <p>
                        Rendered MP4 files, written to the project’s exports
                        folder. Rendering runs locally with FFmpeg and can be
                        cancelled.
                      </p>
                    </div>
                  </div>

                  {exportsError ? (
                    <p className="job-status__error">{exportsError}</p>
                  ) : null}

                  {exportsState === "loading" && exports.length === 0 ? (
                    <p className="job-panel__hint">Loading exports…</p>
                  ) : exports.length === 0 ? (
                    <p className="job-panel__hint">
                      No exports yet. Use “Export” on a clip.
                    </p>
                  ) : (
                    <div className="clips-list">
                      {exports.map((item) => {
                        const clip = clips.find(
                          (candidate) => candidate.id === item.clipId,
                        );
                        const percent = Math.round(item.progress * 100);
                        return (
                          <div className="export-row" key={item.id}>
                            <div className="export-row__main">
                              <div className="export-row__title">
                                <strong>{clip?.name ?? "Clip"}</strong>
                                <span
                                  className={`job-badge job-badge--${item.status}`}
                                >
                                  {item.status === "running"
                                    ? `Rendering ${percent}%`
                                    : item.status}
                                </span>
                              </div>

                              {item.status === "running" ? (
                                <div
                                  className="progress"
                                  role="progressbar"
                                  aria-valuemin={0}
                                  aria-valuemax={100}
                                  aria-valuenow={percent}
                                  aria-label="Export progress"
                                >
                                  <div
                                    className="progress__bar"
                                    style={{ width: `${percent}%` }}
                                  />
                                </div>
                              ) : null}

                              {item.status === "completed" &&
                              item.outputPath ? (
                                <span
                                  className="export-row__path"
                                  title={item.outputPath}
                                >
                                  {item.outputPath}
                                </span>
                              ) : null}

                              {item.status === "failed" &&
                              item.errorMessage ? (
                                <span className="job-status__error">
                                  {item.errorMessage}
                                </span>
                              ) : null}
                            </div>

                            {item.status === "running" ? (
                              <Button
                                size="sm"
                                variant="danger"
                                icon={<Square size={12} />}
                                onClick={() => void cancelExport(item.id)}
                              >
                                Cancel
                              </Button>
                            ) : item.status === "completed" ? (
                              <Button
                                size="sm"
                                variant="ghost"
                                icon={<FolderOpen size={14} />}
                                onClick={() => void revealExport(item.id)}
                              >
                                Folder
                              </Button>
                            ) : null}
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>

                <div className="job-panel" data-panel="processing">
                  <div className="job-panel__head">
                    <div>
                      <span className="field__label">Automatic processing</span>
                      <p>
                        Runs transcription, scene detection, highlights, LLM
                        ranking and creates captioned clips in one go. Imports
                        can start it automatically (Settings → Automation).
                      </p>
                    </div>
                    {activePipeline ? (
                      <Button
                        variant="danger"
                        size="sm"
                        icon={<Square size={13} />}
                        onClick={() => void cancelPipeline(activePipeline.id)}
                      >
                        Cancel
                      </Button>
                    ) : (
                      <Button
                        variant="secondary"
                        size="sm"
                        icon={<Play size={14} />}
                        onClick={() => void startPipeline(selected.id)}
                      >
                        Process
                      </Button>
                    )}
                  </div>

                  {pipelinesError ? (
                    <p className="job-status__error">{pipelinesError}</p>
                  ) : null}

                  {latestPipeline ? (
                    <div className="job-status">
                      <div className="job-status__row">
                        <span
                          className={`job-badge job-badge--${latestPipeline.status}`}
                        >
                          {latestPipeline.status}
                        </span>
                        <span className="job-status__stage">
                          {latestPipeline.stage} · {formatDate(latestPipeline.updatedAt)}
                        </span>
                      </div>

                      {latestPipeline.errorMessage ? (
                        <p className="job-status__error">
                          {latestPipeline.errorMessage}
                        </p>
                      ) : null}

                      <ol className="stage-list">
                        {PIPELINE_STAGES.map((stage) => (
                          <li
                            key={stage}
                            className={`stage-list__item stage-list__item--${stageState(stage, latestPipeline)}`}
                          >
                            {stage}
                          </li>
                        ))}
                      </ol>
                    </div>
                  ) : (
                    <p className="job-panel__hint">
                      No automatic run yet for this file.
                    </p>
                  )}
                </div>

                <div className="job-panel" data-panel="queue">
                  <div className="job-panel__head">
                    <div>
                      <span className="field__label">Job queue</span>
                      <p>
                        Everything the engine is running or waiting on for this
                        project, with real progress. Jobs run one at a time.
                      </p>
                    </div>
                  </div>

                  {activeJobList.length === 0 ? (
                    <p className="job-panel__hint">Nothing is running right now.</p>
                  ) : (
                    <ul className="queue-list">
                      {activeJobList.map((job) => {
                        const percent = Math.round(job.progress * 100);
                        return (
                          <li key={job.id} className="queue-row">
                            <div className="queue-row__head">
                              <strong>{job.jobType.replace(/_/g, " ")}</strong>
                              <span className={`job-badge job-badge--${job.status}`}>
                                {job.status}
                              </span>
                              <span className="queue-row__meta">
                                {media.find((item) => item.id === job.mediaId)?.fileName ??
                                  "project"}
                              </span>
                              <span className="queue-row__percent">{percent}%</span>
                              <Button
                                size="sm"
                                variant="danger"
                                icon={<Square size={12} />}
                                onClick={() => void cancelJob(job.id)}
                              >
                                Cancel
                              </Button>
                            </div>
                            <div
                              className="progress"
                              role="progressbar"
                              aria-valuemin={0}
                              aria-valuemax={100}
                              aria-valuenow={percent}
                              aria-label={`${job.jobType} progress`}
                            >
                              <div
                                className="progress__bar"
                                style={{ width: `${percent}%` }}
                              />
                            </div>
                            {job.currentStage ? (
                              <span className="queue-row__stage">{job.currentStage}</span>
                            ) : null}
                          </li>
                        );
                      })}
                    </ul>
                  )}

                  {recentJobList.length > 0 ? (
                    <>
                      <span className="field__label">Recently finished</span>
                      <ul className="queue-list queue-list--done">
                        {recentJobList.map((job) => (
                          <li key={job.id} className="queue-row queue-row--done">
                            <span className={`job-badge job-badge--${job.status}`}>
                              {job.status}
                            </span>
                            <strong>{job.jobType.replace(/_/g, " ")}</strong>
                            <span className="queue-row__meta">
                              {formatDate(job.updatedAt)}
                            </span>
                            {job.errorMessage ? (
                              <span className="queue-row__error" title={job.errorMessage}>
                                {job.errorMessage}
                              </span>
                            ) : null}
                          </li>
                        ))}
                      </ul>
                    </>
                  ) : null}
                </div>

                <div className="media-stage__footnote">
                  <Clock size={14} aria-hidden="true" />
                  <span>
                    Imported by reference. Removing it from the project never
                    deletes the original file.
                  </span>
                </div>
              </div>
            </>
          ) : (
            <div className="media-stage__empty">
              <EmptyState
                icon={<Film size={24} />}
                title="Import your first recording"
                description="Shortcut reads duration, resolution, codecs and frame rate locally with FFprobe, then extracts a real thumbnail. Nothing is uploaded."
                action={
                  <Button
                    variant="primary"
                    icon={<Upload size={16} />}
                    loading={importing}
                    onClick={() => void handleImport()}
                  >
                    Choose a file
                  </Button>
                }
              />
            </div>
          )}
        </section>
      </div>

      <Modal
        open={pendingRemove !== null}
        title="Remove media from project?"
        description="This removes the reference and the generated thumbnail."
        onClose={() => setPendingRemove(null)}
        footer={
          <>
            <Button onClick={() => setPendingRemove(null)}>Cancel</Button>
            <Button
              variant="danger"
              icon={<Trash2 size={15} />}
              onClick={() => void confirmRemove()}
            >
              Remove from project
            </Button>
          </>
        }
      >
        <p className="modal__text">
          The source file stays exactly where it is:
        </p>
        <code className="path-block">{pendingRemove?.path}</code>
      </Modal>

      {previewScene && selected ? (
        <ScenePreviewModal
          key={previewScene.id}
          scene={previewScene}
          media={selected}
          onClose={() => setPreviewScene(null)}
        />
      ) : null}

      {previewClip && selected ? (
        <ClipPreviewModal
          key={previewClip.id}
          clip={previewClip}
          media={selected}
          onClose={() => setPreviewClip(null)}
        />
      ) : null}

      {editingClip ? (
        <ClipEditorModal
          key={editingClip.id}
          clip={editingClip}
          durationMs={selected?.durationMs ?? null}
          options={clipOptions}
          playerTimeMs={playerTimeMs}
          onClose={() => setEditingClip(null)}
          onSave={updateClip}
          onDelete={deleteClip}
        />
      ) : null}
    </div>
  );
}
