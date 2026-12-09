export type View =
  | "dashboard"
  | "projects"
  | "project"
  | "settings"
  | "automate";

export type BackendState = "starting" | "online" | "offline" | "crashed";

export interface BackendStatus {
  state: BackendState;
  pid: number | null;
  engineVersion: string | null;
  message: string | null;
}

export interface AppInfo {
  version: string;
  tauriVersion: string;
  protocolVersion: string;
  dataDir: string;
  projectsRoot: string;
  databasePath: string;
  logsDir: string;
  osName: string;
  osVersion: string;
  arch: string;
}

export interface GpuInfo {
  vendor: string | null;
  model: string | null;
  totalMemoryBytes: number | null;
  usedMemoryBytes: number | null;
}

export interface DiskInfo {
  name: string;
  mountPoint: string;
  totalBytes: number;
  availableBytes: number;
  removable: boolean;
}

export interface SystemCapabilities {
  cpuBrand: string;
  physicalCores: number;
  logicalCores: number;
  totalMemoryBytes: number;
  availableMemoryBytes: number;
  gpus: GpuInfo[];
  disks: DiskInfo[];
  osName: string;
  osVersion: string;
  arch: string;
}

export interface EngineCapabilities {
  pythonVersion: string;
  platform: string;
  packages: Record<string, boolean>;
  cudaAvailable: boolean;
  cpuCount: number;
  notes: string[];
}

export interface BackendPing {
  engineVersion: string;
  pythonVersion: string;
  protocol: string;
  platform: string;
  capabilities: EngineCapabilities;
}

export interface Project {
  id: string;
  name: string;
  description: string;
  directory: string;
  createdAt: string;
  updatedAt: string;
  mediaCount: number;
  analysisJobCount: number;
  clipCount: number;
}

export interface CreateProjectInput {
  name: string;
  description?: string;
  parentDirectory?: string;
}

export interface DeleteProjectResult {
  folderMoved: boolean;
  folderDeleted: boolean;
  warning: string | null;
}

export interface UpdateInfo {
  current: string;
  latest: string;
  updateAvailable: boolean;
  url: string;
  notes: string | null;
}

export interface MediaFile {
  id: string;
  projectId: string;
  path: string;
  fileName: string;
  sizeBytes: number;
  durationMs: number | null;
  width: number | null;
  height: number | null;
  fps: number | null;
  videoCodec: string | null;
  audioCodec: string | null;
  container: string | null;
  thumbnailPath: string | null;
  /** Converted, player-safe copy when the source codec cannot be played. */
  previewPath: string | null;
  previewSupported: boolean;
  previewNote: string | null;
  fileExists: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface MediaCapabilities {
  available: boolean;
  ffmpegPath: string | null;
  ffprobePath: string | null;
  ffmpegVersion: string | null;
  ffprobeVersion: string | null;
  h264Mf: boolean;
  error: string | null;
}

export type JobStatus =
  | "queued"
  | "running"
  | "completed"
  | "failed"
  | "cancelled";

export interface JobRecord {
  id: string;
  projectId: string;
  mediaId: string | null;
  jobType: string;
  status: JobStatus;
  progress: number;
  currentStage: string | null;
  errorMessage: string | null;
  resultJson: string | null;
  createdAt: string;
  updatedAt: string;
  startedAt: string | null;
  finishedAt: string | null;
}

export interface TranscriptionStatus {
  available: boolean;
  modelName: string;
  modelPath: string | null;
  reason: string | null;
}

export interface TranscriptWord {
  startMs: number;
  endMs: number;
  text: string;
}

export interface TranscriptSegment {
  seq: number;
  startMs: number;
  endMs: number;
  text: string;
  confidence: number | null;
  /** Word-level timings from the speech model (empty for older transcripts). */
  words: TranscriptWord[];
}

export interface TranscriptRecord {
  id: string;
  projectId: string;
  mediaId: string;
  language: string | null;
  modelName: string;
  text: string;
  createdAt: string;
  segments: TranscriptSegment[];
}

export interface SceneItem {
  id: string;
  mediaId: string;
  startMs: number;
  endMs: number;
  thumbnailPath: string | null;
  /** Three-frame strip image for a quick summary of the scene. */
  filmstripPath: string | null;
  /** Horizontal center of the detected subject, 0..1. */
  subjectX: number | null;
  faceConfidence: number | null;
  /** "subject", "action" or "static". */
  label: string | null;
}

export interface HighlightRecord {
  id: string;
  projectId: string;
  mediaId: string;
  startMs: number;
  endMs: number;
  title: string;
  summary: string;
  category: string;
  transcriptExcerpt: string;
  confidence: number;
  scoresJson: string;
  reason: string;
  rank: number | null;
  refinedTitle: string | null;
  refinedSummary: string | null;
  refinedReason: string | null;
  refinedConfidence: number | null;
  createdAt: string;
}

export interface FeedbackSummary {
  up: number;
  down: number;
  /** Adjusted signal weights for the next highlight run (sum to 1). */
  weights: Record<string, number>;
}

export interface ClipSegment {
  seq: number;
  startMs: number;
  endMs: number;
}

export interface ClipSummary {
  id: string;
  projectId: string;
  mediaId: string | null;
  name: string;
  title: string;
  description: string;
  aspectRatio: string;
  cropMode: string;
  status: string;
  segmentCount: number;
  totalDurationMs: number;
  createdAt: string;
  updatedAt: string;
}

export interface ClipDetail extends ClipSummary {
  segments: ClipSegment[];
}

export interface ClipOptions {
  aspectRatios: string[];
  cropModes: string[];
  maxSegments: number;
}

export interface CreateClipInput {
  projectId: string;
  mediaId: string;
  name: string;
  title?: string;
  description?: string;
  aspectRatio?: string;
  cropMode?: string;
  startMs: number;
  endMs: number;
}

export interface UpdateClipInput {
  name: string;
  title: string;
  description: string;
  aspectRatio: string;
  cropMode: string;
  segments: Array<{ startMs: number; endMs: number }>;
}

export interface SubtitleRecord {
  id: string;
  clipId: string;
  format: string;
  content: string;
  styleJson: string;
  createdAt: string;
}

export type ExportStatus = "running" | "completed" | "failed" | "cancelled";

export interface ExportRecord {
  id: string;
  projectId: string;
  clipId: string;
  preset: string;
  outputPath: string | null;
  status: ExportStatus;
  progress: number;
  errorMessage: string | null;
  createdAt: string;
  updatedAt: string;
  completedAt: string | null;
}

export type ModelCategory = "speech" | "ranker";

export interface ModelRequirements {
  minRamMb: number;
  recommendedRamMb: number;
  vramMb: number;
  minCores: number;
}

export interface ModelStatus {
  id: string;
  category: ModelCategory;
  family: string;
  name: string;
  label: string;
  description: string;
  version: string;
  license: string;
  sourceUrl: string;
  requirements: ModelRequirements;
  totalBytes: number;
  installed: boolean;
  installing: boolean;
  progress: number;
  stage: string | null;
  error: string | null;
}

export type CompatibilityRating =
  | "excellent"
  | "good"
  | "marginal"
  | "insufficient";

export interface ModelCompatibility {
  modelId: string;
  score: number;
  rating: CompatibilityRating;
  cpuOk: boolean;
  gpuOk: boolean;
  reasons: string[];
}

export interface GpuSummary {
  name: string;
  vendor: string;
  dedicatedVramMb: number;
  cudaCapable: boolean;
}

export interface HardwareProfile {
  cpuBrand: string;
  physicalCores: number;
  logicalCores: number;
  totalRamMb: number;
  availableRamMb: number;
  gpus: GpuSummary[];
  cudaAvailable: boolean;
  gpuVramMb: number;
  notes: string[];
}

export interface OllamaModel {
  name: string;
  sizeBytes: number;
  parameterSize: string | null;
}

export interface OllamaStatus {
  available: boolean;
  message: string | null;
  models: OllamaModel[];
}

export interface ModelPreferences {
  speechModelId: string;
  rankerModelId: string;
  useGpu: boolean;
  hardware: HardwareProfile;
  ollama: OllamaStatus;
  compatibility: ModelCompatibility[];
}

export interface LlmStatus {
  available: boolean;
  modelName: string;
  modelPath: string | null;
  rankingEnabled: boolean;
  reason: string | null;
}

/**
 * One merged read-out of everything the app needs before an analysis job can
 * start. It is produced once at launch and kept in the store so switching
 * screens never re-runs the probes; only the "Re-check" button refreshes it.
 */
export interface SystemCheckReport {
  media: MediaCapabilities | null;
  speech: TranscriptionStatus | null;
  ranking: LlmStatus | null;
  prefs: ModelPreferences | null;
  error: string | null;
  checkedAt: number;
}

export type PipelineStatus = "running" | "completed" | "failed" | "cancelled";

export interface PipelineRecord {
  id: string;
  projectId: string;
  mediaId: string;
  status: PipelineStatus;
  stage: string;
  autoExport: boolean;
  draftClips: number;
  aspectRatio: string;
  cropMode: string;
  errorMessage: string | null;
  createdAt: string;
  updatedAt: string;
  finishedAt: string | null;
  stages: string[];
}

export interface AutomationSettings {
  autoRunOnImport: boolean;
  autoExport: boolean;
  draftClips: number;
  aspectRatio: string;
  cropMode: string;
  /** Shortest/longest clip the analysis may produce, in milliseconds. */
  minClipMs: number;
  maxClipMs: number;
}

// --- Automate (background watch folder) -------------------------------------

export interface AutomationSchedule {
  id: string;
  /** Local time as "HH:MM". */
  time: string;
  /** Videos one scheduled run may process. */
  maxVideos: number;
}

export type AutomationMode = "immediate" | "scheduled";
export type AutomationOutput = "local" | "youtube" | "instagram";
export type YouTubePrivacy = "private" | "unlisted" | "public";

export interface AutomationCenterSettings {
  backgroundEnabled: boolean;
  watchFolder: string | null;
  mode: AutomationMode;
  schedules: AutomationSchedule[];
  outputKind: AutomationOutput;
  localOutputFolder: string | null;
  youtubePrivacy: YouTubePrivacy;
}

export type WatchedFileStatus =
  | "pending"
  | "processing"
  | "completed"
  | "failed"
  | "skipped";

export interface WatchedFileRecord {
  id: string;
  path: string;
  status: WatchedFileStatus;
  clipsSaved: number;
  errorMessage: string | null;
  discoveredAt: string;
  processedAt: string | null;
}

export interface YouTubeStatus {
  configured: boolean;
  clientId: string;
  hasSecret: boolean;
  hasRefreshToken: boolean;
}

export interface ToastMessage {
  id: string;
  kind: "success" | "error" | "info";
  title: string;
  detail?: string;
}
