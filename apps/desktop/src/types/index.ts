export type View = "dashboard" | "projects" | "settings";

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

export interface ToastMessage {
  id: string;
  kind: "success" | "error" | "info";
  title: string;
  detail?: string;
}
