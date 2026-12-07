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
