import {
  CheckCircle2,
  Cpu,
  FolderClock,
  Gauge,
  HardDrive,
  MinusCircle,
  Plus,
  Sparkles,
  ArrowRight,
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { formatBytes, formatRelative } from "../utils/format";
import type { SystemCapabilities } from "../types";
import { Button } from "../components/common/Button";
import { Card } from "../components/common/Card";
import { EmptyState } from "../components/common/EmptyState";
import { StatusDot } from "../components/common/StatusDot";
import { ProjectCard } from "../components/dashboard/ProjectCard";

function systemDiskFree(capabilities: SystemCapabilities | null): number | null {
  if (!capabilities || capabilities.disks.length === 0) return null;
  const systemDisk =
    capabilities.disks.find((disk) =>
      disk.mountPoint.toLowerCase().startsWith("c:"),
    ) ?? capabilities.disks[0];
  return systemDisk?.availableBytes ?? null;
}

export function Dashboard() {
  const projects = useAppStore((state) => state.projects);
  const projectsState = useAppStore((state) => state.projectsState);
  const projectsError = useAppStore((state) => state.projectsError);
  const loadProjects = useAppStore((state) => state.loadProjects);
  const capabilities = useAppStore((state) => state.capabilities);
  const backend = useAppStore((state) => state.backend);
  const backendError = useAppStore((state) => state.backendError);
  const appInfo = useAppStore((state) => state.appInfo);
  const openCreateModal = useAppStore((state) => state.openCreateModal);
  const openProject = useAppStore((state) => state.openProject);
  const revealProject = useAppStore((state) => state.revealProject);
  const setView = useAppStore((state) => state.setView);

  const recentProjects = projects.slice(0, 3);
  const freeBytes = systemDiskFree(capabilities);
  const gpu = capabilities?.gpus[0];
  const gpuLabel = gpu?.model || gpu?.vendor || "Not detected";

  return (
    <div className="screen">
      <header className="screen__header">
        <div>
          <p className="eyebrow">Workspace</p>
          <h1>Overview</h1>
          <p className="screen__subtitle">
            Everything you need to turn long recordings into short, publishable clips.
          </p>
        </div>
        <Button
          variant="primary"
          icon={<Plus size={16} />}
          onClick={openCreateModal}
        >
          New project
        </Button>
      </header>

      <section className="hero">
        <div className="hero__content">
          <span className="hero__eyebrow">
            <Sparkles size={14} aria-hidden="true" />
            Local-first AI clipping
          </span>
          <h2>Turn long recordings into clips worth posting.</h2>
          <p>
            ClipForge analyzes video on this computer, finds self-contained
            highlights, and gives you a timeline to finish them. Nothing is
            uploaded, and your source files are never modified.
          </p>
          <div className="hero__actions">
            <Button
              variant="primary"
              size="md"
              icon={<Plus size={16} />}
              onClick={openCreateModal}
            >
              Create your first project
            </Button>
            <Button
              variant="ghost"
              size="md"
              iconRight={<ArrowRight size={16} />}
              onClick={() => setView("projects")}
            >
              Browse projects
            </Button>
          </div>
        </div>

        <div className="hero__art" aria-hidden="true">
          <div className="hero-frame">
            <div className="hero-frame__play">
              <span />
            </div>
            <div className="hero-frame__bars">
              <span style={{ width: "82%" }} />
              <span style={{ width: "64%" }} />
              <span style={{ width: "45%" }} />
            </div>
            <div className="hero-frame__timeline">
              <i />
              <i />
              <i />
            </div>
          </div>
          <div className="hero-card hero-card--back" />
          <div className="hero-card hero-card--mid" />
        </div>
      </section>

      <section className="stat-grid" aria-label="Workspace summary">
        <Card className="stat">
          <span className="stat__icon"><FolderClock size={17} /></span>
          <div>
            <span className="stat__label">Projects</span>
            <strong className="stat__value">
              {projectsState === "loading" ? "—" : projects.length}
            </strong>
          </div>
        </Card>
        <Card className="stat">
          <span className="stat__icon"><Gauge size={17} /></span>
          <div>
            <span className="stat__label">AI engine</span>
            <strong className="stat__value stat__value--sm">
              {backend ? <StatusDot state={backend.state} /> : "Checking…"}
            </strong>
          </div>
        </Card>
        <Card className="stat">
          <span className="stat__icon"><Cpu size={17} /></span>
          <div>
            <span className="stat__label">Available RAM</span>
            <strong className="stat__value stat__value--sm">
              {capabilities
                ? formatBytes(capabilities.availableMemoryBytes)
                : "—"}
            </strong>
          </div>
        </Card>
        <Card className="stat">
          <span className="stat__icon"><HardDrive size={17} /></span>
          <div>
            <span className="stat__label">Free disk (C:)</span>
            <strong className="stat__value stat__value--sm">
              {freeBytes !== null ? formatBytes(freeBytes) : "—"}
            </strong>
          </div>
        </Card>
      </section>

      <div className="dashboard-grid">
        <section className="dashboard-grid__main">
          <div className="section-header">
            <div>
              <h2>Recent projects</h2>
              <p>Pick up where you left off.</p>
            </div>
            {projects.length > 0 ? (
              <Button variant="ghost" size="sm" onClick={() => setView("projects")}>
                View all
              </Button>
            ) : null}
          </div>

          {projectsError ? (
            <Card className="notice notice--error">
              <div>
                <strong>Projects could not be loaded</strong>
                <p>{projectsError}</p>
              </div>
              <Button size="sm" onClick={() => void loadProjects()}>
                Retry
              </Button>
            </Card>
          ) : recentProjects.length > 0 ? (
            <div className="project-grid">
              {recentProjects.map((project) => (
                <ProjectCard
                  key={project.id}
                  project={project}
                  onOpen={(id) => void openProject(id)}
                  onReveal={(id) => void revealProject(id)}
                />
              ))}
            </div>
          ) : projectsState === "loading" ? (
            <div className="skeleton skeleton--projects" />
          ) : (
            <Card className="empty-card">
              <EmptyState
                icon={<Sparkles size={22} />}
                title="No projects yet"
                description="Create a project to give your media, analysis results and exports a home."
                action={
                  <Button
                    variant="primary"
                    icon={<Plus size={16} />}
                    onClick={openCreateModal}
                  >
                    New project
                  </Button>
                }
              />
            </Card>
          )}
        </section>

        <aside className="dashboard-grid__side">
          <Card className="panel">
            <div className="section-header section-header--compact">
              <h2>System check</h2>
            </div>
            <ul className="check-list">
              <li>
                <CheckCircle2 size={16} className="check-list__ok" />
                <div>
                  <strong>Desktop shell</strong>
                  <span>ClipForge v{appInfo?.version ?? "0.1.0"} on {appInfo?.osName ?? "Windows"}</span>
                </div>
              </li>
              <li>
                <CheckCircle2 size={16} className="check-list__ok" />
                <div>
                  <strong>Project database</strong>
                  <span>{appInfo ? "SQLite ready" : "Connecting…"}</span>
                </div>
              </li>
              <li>
                {backend?.state === "online" ? (
                  <CheckCircle2 size={16} className="check-list__ok" />
                ) : (
                  <MinusCircle size={16} className="check-list__warn" />
                )}
                <div>
                  <strong>Local AI engine</strong>
                  <span>
                    {backendError ??
                      backend?.message ??
                      "Python process status is reported by the Rust supervisor."}
                  </span>
                </div>
              </li>
              <li>
                <Cpu size={16} className="check-list__neutral" />
                <div>
                  <strong>{gpuLabel}</strong>
                  <span>CPU-first pipeline · GPU acceleration is optional</span>
                </div>
              </li>
            </ul>
          </Card>

          <Card className="panel panel--muted">
            <p className="eyebrow">Media library</p>
            <h3>Import and inspect recordings</h3>
            <p className="panel__text">
              Open a project to import video or audio. ClipForge reads real
              FFprobe metadata, extracts a thumbnail and plays supported files
              locally. Transcription and analysis come next.
            </p>
          </Card>

          {projects[0] ? (
            <Card className="panel panel--muted">
              <p className="eyebrow">Last activity</p>
              <h3>{projects[0].name}</h3>
              <p className="panel__text">
                Updated {formatRelative(projects[0].updatedAt)} ·{" "}
                {projects[0].mediaCount} media file
                {projects[0].mediaCount === 1 ? "" : "s"}
              </p>
            </Card>
          ) : null}
        </aside>
      </div>
    </div>
  );
}
