import { create } from "zustand";
import { api, toApiError } from "../services/api";
import type {
  AppInfo,
  BackendStatus,
  CreateProjectInput,
  Project,
  SystemCapabilities,
  ToastMessage,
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
  revealProject: (projectId: string) => Promise<void>;
  revealAppPath: (kind: "projects" | "data" | "logs" | "database") => Promise<void>;
  setBackendStatus: (status: BackendStatus) => void;
  pushToast: (toast: Omit<ToastMessage, "id">) => void;
  dismissToast: (id: string) => void;
}

let toastCounter = 0;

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
