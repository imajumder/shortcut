import { useMemo } from "react";
import { FolderClock, Plus, ArrowRight } from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { Button } from "../components/common/Button";
import { Card } from "../components/common/Card";
import { EmptyState } from "../components/common/EmptyState";
import { ProjectCard } from "../components/dashboard/ProjectCard";
import { SystemCheck } from "../components/dashboard/SystemCheck";

export function Dashboard() {
  const projects = useAppStore((state) => state.projects);
  const projectsState = useAppStore((state) => state.projectsState);
  const projectsError = useAppStore((state) => state.projectsError);
  const loadProjects = useAppStore((state) => state.loadProjects);
  const openCreateModal = useAppStore((state) => state.openCreateModal);
  const openProject = useAppStore((state) => state.openProject);
  const revealProject = useAppStore((state) => state.revealProject);
  const removeProject = useAppStore((state) => state.removeProject);
  const setView = useAppStore((state) => state.setView);

  const recentProjects = projects.slice(0, 3);

  // Real counters from the project rows, not placeholders.
  const totals = useMemo(
    () => ({
      projects: projects.length,
      media: projects.reduce((total, project) => total + project.mediaCount, 0),
      clips: projects.reduce((total, project) => total + project.clipCount, 0),
      jobs: projects.reduce(
        (total, project) => total + project.analysisJobCount,
        0,
      ),
    }),
    [projects],
  );

  const stats = [
    { label: "Projects", value: totals.projects, hint: "in your library" },
    { label: "Media", value: totals.media, hint: "files imported" },
    { label: "Clips", value: totals.clips, hint: "drafted or edited" },
    { label: "Analysis jobs", value: totals.jobs, hint: "runs recorded" },
  ];

  return (
    <div className="screen">
      <header className="screen__header">
        <div>
          <h1>Overview</h1>
          <p className="screen__subtitle">
            Local clipping workspace. Everything runs on this computer.
          </p>
        </div>
        <Button variant="primary" icon={<Plus size={16} />} onClick={openCreateModal}>
          New project
        </Button>
      </header>

      <div className="stat-grid">
        {stats.map((stat) => (
          <div className="stat-card" key={stat.label}>
            <span className="stat-card__label">
              <span className="stat-card__dot" aria-hidden="true" />
              {stat.label}
            </span>
            <strong className="stat-card__value">{stat.value}</strong>
            <span className="stat-card__hint">{stat.hint}</span>
          </div>
        ))}
      </div>

      <SystemCheck />

      <section className="section" aria-label="Recent projects">
        <div className="section-header">
          <h2>Recent projects</h2>
          {projects.length > 0 ? (
            <Button
              variant="ghost"
              size="sm"
              iconRight={<ArrowRight size={14} />}
              onClick={() => setView("projects")}
            >
              View all
            </Button>
          ) : null}
        </div>

        {projectsState === "loading" ? (
          <div className="project-grid">
            {[0, 1, 2].map((index) => (
              <div key={index} className="skeleton skeleton--card" />
            ))}
          </div>
        ) : projectsError ? (
          <Card className="panel">
            <p className="text-muted">{projectsError}</p>
            <Button variant="secondary" size="sm" onClick={() => void loadProjects()}>
              Try again
            </Button>
          </Card>
        ) : recentProjects.length === 0 ? (
          <Card className="panel">
            <EmptyState
              icon={<FolderClock size={22} />}
              title="No projects yet"
              description="Create a project, import a recording, and Shortcut finds the highlights."
              action={
                <Button variant="primary" icon={<Plus size={16} />} onClick={openCreateModal}>
                  New project
                </Button>
              }
            />
          </Card>
        ) : (
          <div className="project-grid">
            {recentProjects.map((project) => (
              <ProjectCard
                key={project.id}
                project={project}
                onOpen={(projectId) => void openProject(projectId)}
                onReveal={(projectId) => void revealProject(projectId)}
                onDelete={removeProject}
              />
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
