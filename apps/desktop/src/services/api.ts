import { invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  BackendPing,
  BackendStatus,
  ClipDetail,
  ClipOptions,
  ClipSummary,
  CreateClipInput,
  CreateProjectInput,
  ExportRecord,
  HighlightRecord,
  JobRecord,
  MediaCapabilities,
  MediaFile,
  Project,
  SceneItem,
  SystemCapabilities,
  TranscriptRecord,
  TranscriptionStatus,
  UpdateClipInput,
} from "../types";
/**
 * The only place the renderer talks to Tauri. Screens and stores call these
 * functions; they never call `invoke` directly.
 */
export const api = {
  getAppInfo: () => invoke<AppInfo>("get_app_info"),

  getSystemCapabilities: () =>
    invoke<SystemCapabilities>("get_system_capabilities"),

  getBackendStatus: () => invoke<BackendStatus>("get_backend_status"),

  pingBackend: () => invoke<BackendPing>("ping_backend"),

  listProjects: () => invoke<Project[]>("list_projects"),

  createProject: (input: CreateProjectInput) =>
    invoke<Project>("create_project", { input }),

  revealProject: (projectId: string) =>
    invoke<void>("reveal_project", { projectId }),

  revealAppPath: (kind: "projects" | "data" | "logs" | "database") =>
    invoke<void>("reveal_app_path", { kind }),

  getMediaCapabilities: () =>
    invoke<MediaCapabilities>("get_media_capabilities"),

  listMedia: (projectId: string) =>
    invoke<MediaFile[]>("list_media", { projectId }),

  importMedia: (projectId: string, path: string) =>
    invoke<MediaFile>("import_media", { projectId, path }),

  removeMedia: (mediaId: string) =>
    invoke<void>("remove_media", { mediaId }),

  listJobs: (projectId: string) =>
    invoke<JobRecord[]>("list_jobs", { projectId }),

  startJob: (projectId: string, mediaId: string, jobType: string) =>
    invoke<JobRecord>("start_job", { projectId, mediaId, jobType }),

  cancelJob: (jobId: string) =>
    invoke<JobRecord>("cancel_job", { jobId }),

  getTranscriptionStatus: () =>
    invoke<TranscriptionStatus>("get_transcription_status"),

  getTranscript: (mediaId: string) =>
    invoke<TranscriptRecord | null>("get_transcript", { mediaId }),

  listScenes: (mediaId: string) =>
    invoke<SceneItem[]>("list_scenes", { mediaId }),

  listHighlights: (mediaId: string) =>
    invoke<HighlightRecord[]>("list_highlights", { mediaId }),

  getClipOptions: () => invoke<ClipOptions>("get_clip_options"),

  createClip: (input: CreateClipInput) =>
    invoke<ClipDetail>("create_clip", { input }),

  listClips: (projectId: string) =>
    invoke<ClipSummary[]>("list_clips", { projectId }),

  getClip: (clipId: string) => invoke<ClipDetail>("get_clip", { clipId }),

  updateClip: (clipId: string, input: UpdateClipInput) =>
    invoke<ClipDetail>("update_clip", { clipId, input }),

  deleteClip: (clipId: string) =>
    invoke<boolean>("delete_clip", { clipId }),

  listExports: (projectId: string) =>
    invoke<ExportRecord[]>("list_exports", { projectId }),

  startExport: (clipId: string) =>
    invoke<ExportRecord>("start_export", { clipId }),

  cancelExport: (exportId: string) =>
    invoke<ExportRecord>("cancel_export", { exportId }),

  revealExport: (exportId: string) =>
    invoke<void>("reveal_export", { exportId }),
};

export class ApiError extends Error {
  readonly code: string | null;

  constructor(message: string, code: string | null = null) {
    super(message);
    this.name = "ApiError";
    this.code = code;
  }
}

/** Normalise Tauri command failures into a readable, typed error. */
export function toApiError(error: unknown): ApiError {
  if (error instanceof ApiError) return error;

  if (typeof error === "string") {
    return new ApiError(error);
  }

  if (typeof error === "object" && error !== null) {
    const record = error as Record<string, unknown>;
    const message =
      typeof record.message === "string"
        ? record.message
        : "An unexpected error occurred.";
    const code = typeof record.code === "string" ? record.code : null;
    return new ApiError(message, code);
  }

  return new ApiError("An unexpected error occurred.");
}
