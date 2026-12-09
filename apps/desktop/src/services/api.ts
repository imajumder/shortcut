import { invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  AutomationCenterSettings,
  AutomationSettings,
  BackendPing,
  BackendStatus,
  ClipDetail,
  ClipOptions,
  ClipSummary,
  CreateClipInput,
  CreateProjectInput,
  DeleteProjectResult,
  ExportRecord,
  FeedbackSummary,
  HardwareProfile,
  HighlightRecord,
  JobRecord,
  LlmStatus,
  MediaCapabilities,
  MediaFile,
  ModelPreferences,
  ModelStatus,
  OllamaStatus,
  PipelineRecord,
  Project,
  SceneItem,
  SubtitleRecord,
  SystemCapabilities,
  TranscriptRecord,
  TranscriptionStatus,
  UpdateClipInput,
  UpdateInfo,
  WatchedFileRecord,
  YouTubeStatus,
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

  /** Opens the project's GitHub repository in the default browser. */
  openProjectRepository: () => invoke<void>("open_project_repository"),

  /** Opens a release link; the backend only allows our own repository. */
  openReleaseUrl: (url: string) => invoke<void>("open_release_url", { url }),

  checkForUpdates: () => invoke<UpdateInfo>("check_for_updates"),

  listProjects: () => invoke<Project[]>("list_projects"),

  createProject: (input: CreateProjectInput) =>
    invoke<Project>("create_project", { input }),

  /** Removes the project; with deleteFiles its folder goes to the Recycle Bin. */
  deleteProject: (projectId: string, deleteFiles: boolean) =>
    invoke<DeleteProjectResult>("delete_project", { projectId, deleteFiles }),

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

  /** Peak envelope for the editor waveform (needs a transcript's audio). */
  getWaveform: (mediaId: string, buckets?: number) =>
    invoke<number[]>("get_waveform", { mediaId, buckets }),

  /** Build a playable proxy for a codec/container the player cannot decode. */
  createPreview: (mediaId: string) =>
    invoke<MediaFile>("create_preview", { mediaId }),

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

  mergeScenes: (firstId: string, secondId: string) =>
    invoke<SceneItem>("merge_scenes", { firstId, secondId }),

  splitScene: (sceneId: string, atMs: number) =>
    invoke<SceneItem[]>("split_scene", { sceneId, atMs }),

  listHighlights: (mediaId: string) =>
    invoke<HighlightRecord[]>("list_highlights", { mediaId }),

  setHighlightFeedback: (highlightId: string, verdict: "up" | "down") =>
    invoke<FeedbackSummary>("set_highlight_feedback", { highlightId, verdict }),

  getHighlightFeedback: (projectId: string) =>
    invoke<FeedbackSummary>("get_highlight_feedback", { projectId }),

  getClipOptions: () => invoke<ClipOptions>("get_clip_options"),

  createClip: (input: CreateClipInput) =>
    invoke<ClipDetail>("create_clip", { input }),

  listClips: (projectId: string) =>
    invoke<ClipSummary[]>("list_clips", { projectId }),

  getClip: (clipId: string) => invoke<ClipDetail>("get_clip", { clipId }),

  /** Track the subject and store a smart-crop plan for this clip. */
  planClipReframe: (clipId: string) =>
    invoke<ClipDetail>("plan_clip_reframe", { clipId }),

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

  listModels: () => invoke<ModelStatus[]>("list_models"),

  installModel: (modelId: string) =>
    invoke<ModelStatus>("install_model", { modelId }),

  cancelModelInstall: (modelId: string) =>
    invoke<ModelStatus>("cancel_model_install", { modelId }),

  removeModel: (modelId: string) =>
    invoke<ModelStatus>("remove_model", { modelId }),

  getModelPreferences: () =>
    invoke<ModelPreferences>("get_model_preferences"),

  setSpeechModel: (modelId: string) =>
    invoke<void>("set_speech_model", { modelId }),

  setRankerModel: (modelId: string) =>
    invoke<void>("set_ranker_model", { modelId }),

  setUseGpu: (enabled: boolean) => invoke<void>("set_use_gpu", { enabled }),

  getHardwareProfile: () => invoke<HardwareProfile>("get_hardware_profile"),

  listOllamaModels: () => invoke<OllamaStatus>("list_ollama_models"),

  getClipCaptions: (clipId: string) =>
    invoke<SubtitleRecord | null>("get_clip_captions", { clipId }),

  generateClipCaptions: (clipId: string) =>
    invoke<SubtitleRecord>("generate_clip_captions", { clipId }),

  saveClipCaptions: (clipId: string, content: string) =>
    invoke<SubtitleRecord>("save_clip_captions", { clipId, content }),

  setClipCaptionStyle: (clipId: string, preset: string) =>
    invoke<SubtitleRecord>("set_clip_caption_style", { clipId, preset }),

  deleteClipCaptions: (clipId: string) =>
    invoke<boolean>("delete_clip_captions", { clipId }),

  getLlmStatus: () => invoke<LlmStatus>("get_llm_status"),

  setLlmRankingEnabled: (enabled: boolean) =>
    invoke<LlmStatus>("set_llm_ranking_enabled", { enabled }),

  listPipelines: (projectId: string) =>
    invoke<PipelineRecord[]>("list_pipelines", { projectId }),

  startPipeline: (projectId: string, mediaId: string) =>
    invoke<PipelineRecord>("start_pipeline", { projectId, mediaId }),

  cancelPipeline: (pipelineId: string) =>
    invoke<PipelineRecord>("cancel_pipeline", { pipelineId }),

  getAutomationSettings: () =>
    invoke<AutomationSettings>("get_automation_settings"),

  setAutomationSettings: (input: AutomationSettings) =>
    invoke<AutomationSettings>("set_automation_settings", { input }),

  // --- Automate (background watch folder) -----------------------------------

  getAutomationCenterSettings: () =>
    invoke<AutomationCenterSettings>("get_automation_center_settings"),

  setAutomationCenterSettings: (input: AutomationCenterSettings) =>
    invoke<AutomationCenterSettings>("set_automation_center_settings", { input }),

  listWatchedFiles: (limit?: number) =>
    invoke<WatchedFileRecord[]>("list_watched_files", { limit }),

  scanWatchFolderNow: () => invoke<number>("scan_watch_folder_now"),

  getYouTubeStatus: () => invoke<YouTubeStatus>("get_youtube_status"),

  saveYouTubeCredentials: (
    clientId: string,
    clientSecret: string,
    refreshToken: string,
  ) =>
    invoke<YouTubeStatus>("save_youtube_credentials", {
      clientId,
      clientSecret,
      refreshToken,
    }),

  clearYouTubeCredentials: () => invoke<YouTubeStatus>("clear_youtube_credentials"),

  verifyYouTube: () => invoke<string>("verify_youtube"),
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
