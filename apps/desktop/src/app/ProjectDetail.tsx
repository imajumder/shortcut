import { useEffect, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ArrowLeft,
  Clock,
  Film,
  Fingerprint,
  FolderOpen,
  Music,
  RefreshCw,
  Square,
  Trash2,
  Upload,
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import type { JobRecord, MediaFile } from "../types";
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

const MEDIA_EXTENSIONS = [
  "mp4",
  "m4v",
  "mov",
  "mkv",
  "webm",
  "avi",
  "wmv",
  "flv",
  "mpg",
  "mpeg",
  "ts",
  "m2ts",
  "mts",
  "3gp",
  "ogv",
  "mp3",
  "m4a",
  "aac",
  "wav",
  "flac",
  "ogg",
  "opus",
  "wma",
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

function isActiveJob(job: JobRecord): boolean {
  return job.status === "queued" || job.status === "running";
}

function MediaPreview({ media }: { media: MediaFile }) {
  const [playbackError, setPlaybackError] = useState<string | null>(null);
  const source = convertFileSrc(media.path);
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
            ClipForge cannot find <code>{media.path}</code>. Move the file back,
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
          <strong>Preview is not available for this file</strong>
          <p>{media.previewNote}</p>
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
  const revealProject = useAppStore((state) => state.revealProject);
  const pushToast = useAppStore((state) => state.pushToast);

  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [pendingRemove, setPendingRemove] = useState<MediaFile | null>(null);

  // Job updates come from the Rust job manager, which persists every state
  // change before emitting it. The listener is removed on unmount.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    void listen<JobRecord>("job://updated", (event) => {
      applyJobUpdate(event.payload);
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [applyJobUpdate]);

  const project = projects.find((item) => item.id === activeProjectId) ?? null;
  const selected =
    media.find((item) => item.id === selectedId) ?? media[0] ?? null;

  const selectedJobs = selected
    ? jobs.filter((job) => job.mediaId === selected.id)
    : [];
  const latestJob = selectedJobs[0] ?? null;
  const activeJob = selectedJobs.find(isActiveJob) ?? null;
  const fingerprint =
    latestJob?.status === "completed"
      ? parseFingerprint(latestJob.resultJson)
      : null;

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
        </aside>

        <section className="media-stage">
          {selected ? (
            <>
              <div className="media-stage__viewer">
                <MediaPreview key={selected.id} media={selected} />
              </div>

              <div className="media-stage__info">
                <div className="media-stage__heading">
                  <div>
                    <h2 title={selected.fileName}>{selected.fileName}</h2>
                    <p>
                      {formatDuration(selected.durationMs)} ·{" "}
                      {resolutionLabel(selected)}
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

                <div className="job-panel">
                  <div className="job-panel__head">
                    <div>
                      <span className="field__label">Content scan</span>
                      <p>
                        Reads the file once to compute its SHA-256 fingerprint
                        and detect the container. Runs locally and can be
                        cancelled.
                      </p>
                    </div>
                    {activeJob ? (
                      <Button
                        variant="danger"
                        size="sm"
                        icon={<Square size={13} />}
                        onClick={() => void cancelJob(activeJob.id)}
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

                  {latestJob ? (
                    <div className="job-status">
                      <div className="job-status__row">
                        <span
                          className={`job-badge job-badge--${latestJob.status}`}
                        >
                          {JOB_STATUS_LABEL[latestJob.status]}
                        </span>
                        <span className="job-status__stage">
                          {latestJob.currentStage
                            ? `${latestJob.currentStage} · `
                            : ""}
                          {isActiveJob(latestJob)
                            ? `${Math.round(latestJob.progress * 100)}%`
                            : formatDate(latestJob.updatedAt)}
                        </span>
                      </div>

                      {isActiveJob(latestJob) ? (
                        <div
                          className="progress"
                          role="progressbar"
                          aria-valuemin={0}
                          aria-valuemax={100}
                          aria-valuenow={Math.round(latestJob.progress * 100)}
                          aria-label="Content scan progress"
                        >
                          <div
                            className="progress__bar"
                            style={{
                              width: `${Math.round(latestJob.progress * 100)}%`,
                            }}
                          />
                        </div>
                      ) : null}

                      {latestJob.status === "failed" &&
                      latestJob.errorMessage ? (
                        <p className="job-status__error">
                          {latestJob.errorMessage}
                        </p>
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
                description="ClipForge reads duration, resolution, codecs and frame rate locally with FFprobe, then extracts a real thumbnail. Nothing is uploaded."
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
    </div>
  );
}
