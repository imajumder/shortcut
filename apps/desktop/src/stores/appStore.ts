import { create } from "zustand";
import { api, toApiError } from "../services/api";
import type {
  AppInfo,
  BackendStatus,
  CreateProjectInput,
  HighlightRecord,
  JobRecord,
  MediaFile,
  Project,
  SceneItem,
  SystemCapabilities,
  ToastMessage,
  TranscriptRecord,
  TranscriptionStatus,
  View,
} from "../types";

type LoadState = "idle" | "loading" | "ready" | "error";

interface AppStore {
  view: View;
  setView: (view: View) => void;

  createModalOpen: boolean;
  openCreateModal: () => void;
  closeCreateModal: () => void;

  appInfo: AppInfo | null;
  appInfoError: string | null;
  projects: Project[];
  projectsState: LoadState;
  projectsError: string | null;

  activeProjectId: string | null;
  media: MediaFile[];
  mediaState: LoadState;
  mediaError: string | null;
  importing: boolean;
  importingFileName: string | null;

  jobs: JobRecord[];
  jobsState: LoadState;
  jobsError: string | null;

  transcriptionStatus: TranscriptionStatus | null;
  transcript: TranscriptRecord | null;
  transcriptForId: string | null;
  transcriptState: LoadState;
  transcriptError: string | null;

  scenes: SceneItem[];
  scenesForId: string | null;
  scenesState: LoadState;
  scenesError: string | null;

  highlights: HighlightRecord[];
  highlightsForId: string | null;
  highlightsState: LoadState;
  highlightsError: string | null;

  capabilities: SystemCapabilities | null;
  capabilitiesState: LoadState;
  capabilitiesError: string | null;

  backend: BackendStatus | null;
  backendError: string | null;

  toasts: ToastMessage[];

  initialize: () => Promise<void>;
  loadProjects: () => Promise<void>;
  loadAppInfo: () => Promise<void>;
  loadCapabilities: () => Promise<void>;
  refreshBackend: () => Promise<void>;
  createProject: (input: CreateProjectInput) => Promise<Project | null>;
  openProject: (projectId: string) => Promise<void>;
  closeProject: () => void;
  loadMedia: (projectId?: string) => Promise<void>;
  importMedia: (path: string) => Promise<MediaFile | null>;
  removeMedia: (mediaId: string) => Promise<void>;
  loadJobs: (projectId?: string) => Promise<void>;
  startJob: (mediaId: string, jobType: string) => Promise<void>;
  cancelJob: (jobId: string) => Promise<void>;
  applyJobUpdate: (job: JobRecord) => void;
  loadTranscriptionStatus: () => Promise<void>;
  loadTranscript: (mediaId: string) => Promise<void>;
  loadScenes: (mediaId: string) => Promise<void>;
  loadHighlights: (mediaId: string) => Promise<void>;
  revealProject: (projectId: string) => Promise<void>;
  revealAppPath: (kind: "projects" | "data" | "logs" | "database") => Promise<void>;
  setBackendStatus: (status: BackendStatus) => void;
  pushToast: (toast: Omit<ToastMessage, "id">) => void;
  dismissToast: (id: string) => void;
}

let toastCounter = 0;

function fileNameFromPath(path: string): string {
  return path.split(/[\\/]/).pop() || "media file";
}

export const useAppStore = create<AppStore>((set, get) => ({
  view: "dashboard",
  setView: (view) => set({ view }),

  createModalOpen: false,
  openCreateModal: () => set({ createModalOpen: true }),
  closeCreateModal: () => set({ createModalOpen: false }),

  appInfo: null,
  appInfoError: null,
  projects: [],
  projectsState: "idle",
  projectsError: null,

  activeProjectId: null,
  media: [],
  mediaState: "idle",
  mediaError: null,
  importing: false,
  importingFileName: null,

  jobs: [],
  jobsState: "idle",
  jobsError: null,

  transcriptionStatus: null,
  transcript: null,
  transcriptForId: null,
  transcriptState: "idle",
  transcriptError: null,

  scenes: [],
  scenesForId: null,
  scenesState: "idle",
  scenesError: null,

  highlights: [],
  highlightsForId: null,
  highlightsState: "idle",
  highlightsError: null,

  capabilities: null,
  capabilitiesState: "idle",
  capabilitiesError: null,

  backend: null,
  backendError: null,

  toasts: [],

  initialize: async () => {
    await Promise.allSettled([
      get().loadAppInfo(),
      get().loadProjects(),
      get().loadCapabilities(),
      get().refreshBackend(),
    ]);
  },

  loadProjects: async () => {
    set({ projectsState: "loading", projectsError: null });
    try {
      const projects = await api.listProjects();
      set({ projects, projectsState: "ready" });
    } catch (error) {
      const apiError = toApiError(error);
      set({ projectsState: "error", projectsError: apiError.message });
    }
  },

  loadAppInfo: async () => {
    try {
      const appInfo = await api.getAppInfo();
      set({ appInfo, appInfoError: null });
    } catch (error) {
      set({ appInfoError: toApiError(error).message });
    }
  },

  loadCapabilities: async () => {
    set({ capabilitiesState: "loading", capabilitiesError: null });
    try {
      const capabilities = await api.getSystemCapabilities();
      set({ capabilities, capabilitiesState: "ready" });
    } catch (error) {
      set({
        capabilitiesState: "error",
        capabilitiesError: toApiError(error).message,
      });
    }
  },

  refreshBackend: async () => {
    try {
      const backend = await api.getBackendStatus();
      set({ backend, backendError: null });
    } catch (error) {
      set({ backendError: toApiError(error).message });
    }
  },

  createProject: async (input) => {
    try {
      const project = await api.createProject(input);
      set((state) => ({
        projects: [project, ...state.projects],
        projectsState: "ready",
        view: "projects",
      }));
      get().pushToast({
        kind: "success",
        title: "Project created",
        detail: project.name,
      });
      return project;
    } catch (error) {
      const apiError = toApiError(error);
      get().pushToast({
        kind: "error",
        title: "Could not create project",
        detail: apiError.message,
      });
      return null;
    }
  },

  openProject: async (projectId) => {
    set({
      activeProjectId: projectId,
      view: "project",
      media: [],
      mediaState: "idle",
      mediaError: null,
      jobs: [],
      jobsState: "idle",
      jobsError: null,
      scenes: [],
      scenesForId: null,
      scenesState: "idle",
      scenesError: null,
      highlights: [],
      highlightsForId: null,
      highlightsState: "idle",
      highlightsError: null,
    });
    await Promise.all([get().loadMedia(projectId), get().loadJobs(projectId)]);
  },

  closeProject: () =>
    set({
      activeProjectId: null,
      view: "projects",
      media: [],
      mediaState: "idle",
      mediaError: null,
      jobs: [],
      jobsState: "idle",
      jobsError: null,
      scenes: [],
      scenesForId: null,
      scenesState: "idle",
      scenesError: null,
      highlights: [],
      highlightsForId: null,
      highlightsState: "idle",
      highlightsError: null,
    }),

  loadMedia: async (projectId) => {
    const id = projectId ?? get().activeProjectId;
    if (!id) return;

    set({ mediaState: "loading", mediaError: null });
    try {
      const media = await api.listMedia(id);
      // Ignore a response that arrived after the user navigated away.
      if (get().activeProjectId !== id) return;
      set({ media, mediaState: "ready" });
    } catch (error) {
      if (get().activeProjectId !== id) return;
      set({ mediaState: "error", mediaError: toApiError(error).message });
    }
  },

  importMedia: async (path) => {
    const projectId = get().activeProjectId;
    if (!projectId) return null;

    set({ importing: true, importingFileName: fileNameFromPath(path) });
    try {
      const media = await api.importMedia(projectId, path);
      if (get().activeProjectId !== projectId) {
        // The import succeeded but the user moved to another project; do not
        // append this file to the wrong media list.
        void get().loadProjects();
        return media;
      }
      set((state) => ({
        media: [...state.media, media],
        mediaState: "ready",
        mediaError: null,
      }));
      get().pushToast({
        kind: "success",
        title: "Media added",
        detail: media.fileName,
      });
      void get().loadProjects();
      return media;
    } catch (error) {
      get().pushToast({
        kind: "error",
        title: "Could not import media",
        detail: toApiError(error).message,
      });
      return null;
    } finally {
      set({ importing: false, importingFileName: null });
    }
  },

  removeMedia: async (mediaId) => {
    try {
      await api.removeMedia(mediaId);
      set((state) => ({
        media: state.media.filter((item) => item.id !== mediaId),
      }));
      get().pushToast({
        kind: "success",
        title: "Removed from project",
        detail: "The original file on disk was not changed.",
      });
      void get().loadProjects();
      void get().loadJobs();
    } catch (error) {
      get().pushToast({
        kind: "error",
        title: "Could not remove media",
        detail: toApiError(error).message,
      });
    }
  },

  loadJobs: async (projectId) => {
    const id = projectId ?? get().activeProjectId;
    if (!id) return;

    set({ jobsState: "loading", jobsError: null });
    try {
      const jobs = await api.listJobs(id);
      if (get().activeProjectId !== id) return;
      set({ jobs, jobsState: "ready" });
    } catch (error) {
      if (get().activeProjectId !== id) return;
      set({ jobsState: "error", jobsError: toApiError(error).message });
    }
  },

  startJob: async (mediaId, jobType) => {
    const projectId = get().activeProjectId;
    if (!projectId) return;

    try {
      const job = await api.startJob(projectId, mediaId, jobType);
      get().applyJobUpdate(job);
    } catch (error) {
      get().pushToast({
        kind: "error",
        title: "Could not start the job",
        detail: toApiError(error).message,
      });
    }
  },

  cancelJob: async (jobId) => {
    try {
      const job = await api.cancelJob(jobId);
      get().applyJobUpdate(job);
    } catch (error) {
      get().pushToast({
        kind: "error",
        title: "Could not cancel the job",
        detail: toApiError(error).message,
      });
    }
  },

  applyJobUpdate: (job) => {
    set((state) => ({
      jobs: [job, ...state.jobs.filter((item) => item.id !== job.id)],
      jobsState: "ready",
      jobsError: null,
    }));
    // A finished transcription is persisted by Rust before this event, so
    // reloading here always reads the saved transcript.
    if (
      job.status === "completed" &&
      job.jobType === "transcribe" &&
      job.mediaId
    ) {
      void get().loadTranscript(job.mediaId);
    }
    if (job.status === "completed" && job.jobType === "detect_scenes" && job.mediaId) {
      void get().loadScenes(job.mediaId);
    }
    if (job.status === "completed" && job.jobType === "detect_highlights" && job.mediaId) {
      void get().loadHighlights(job.mediaId);
    }
  },

  loadTranscriptionStatus: async () => {
    try {
      const transcriptionStatus = await api.getTranscriptionStatus();
      set({ transcriptionStatus });
    } catch (error) {
      set({
        transcriptionStatus: {
          available: false,
          modelName: "tiny",
          modelPath: null,
          reason: toApiError(error).message,
        },
      });
    }
  },

  loadScenes: async (mediaId) => {
    set({
      scenesForId: mediaId,
      scenes: [],
      scenesState: "loading",
      scenesError: null,
    });
    try {
      const scenes = await api.listScenes(mediaId);
      if (get().scenesForId !== mediaId) return;
      set({ scenes, scenesState: "ready" });
    } catch (error) {
      if (get().scenesForId !== mediaId) return;
      set({ scenesState: "error", scenesError: toApiError(error).message });
    }
  },

  loadHighlights: async (mediaId) => {
    set({
      highlightsForId: mediaId,
      highlights: [],
      highlightsState: "loading",
      highlightsError: null,
    });
    try {
      const highlights = await api.listHighlights(mediaId);
      if (get().highlightsForId !== mediaId) return;
      set({ highlights, highlightsState: "ready" });
    } catch (error) {
      if (get().highlightsForId !== mediaId) return;
      set({
        highlightsState: "error",
        highlightsError: toApiError(error).message,
      });
    }
  },

  loadTranscript: async (mediaId) => {
    set({
      transcriptForId: mediaId,
      transcript: null,
      transcriptState: "loading",
      transcriptError: null,
    });
    try {
      const transcript = await api.getTranscript(mediaId);
      if (get().transcriptForId !== mediaId) return;
      set({ transcript, transcriptState: "ready" });
    } catch (error) {
      if (get().transcriptForId !== mediaId) return;
      set({
        transcriptState: "error",
        transcriptError: toApiError(error).message,
      });
    }
  },

  revealProject: async (projectId) => {
    try {
      await api.revealProject(projectId);
    } catch (error) {
      get().pushToast({
        kind: "error",
        title: "Could not open project folder",
        detail: toApiError(error).message,
      });
    }
  },

  revealAppPath: async (kind) => {
    try {
      await api.revealAppPath(kind);
    } catch (error) {
      get().pushToast({
        kind: "error",
        title: "Could not open folder",
        detail: toApiError(error).message,
      });
    }
  },

  setBackendStatus: (backend) => set({ backend, backendError: null }),

  pushToast: (toast) => {
    const id = `toast-${++toastCounter}`;
    set((state) => ({ toasts: [...state.toasts, { ...toast, id }] }));
    window.setTimeout(() => {
      get().dismissToast(id);
    }, 6000);
  },

  dismissToast: (id) =>
    set((state) => ({ toasts: state.toasts.filter((toast) => toast.id !== id) })),
}));
