import { useMemo, useState } from "react";
import { FolderKanban, Plus, RefreshCw, Search } from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { Button } from "../components/common/Button";
import { Card } from "../components/common/Card";
import { EmptyState } from "../components/common/EmptyState";
import { ProjectCard } from "../components/dashboard/ProjectCard";

export function Projects() {
  const projects = useAppStore((state) => state.projects);
  const projectsState = useAppStore((state) => state.projectsState);
  const projectsError = useAppStore((state) => state.projectsError);
  const loadProjects = useAppStore((state) => state.loadProjects);
  const openCreateModal = useAppStore((state) => state.openCreateModal);
  const openProject = useAppStore((state) => state.openProject);
  const revealProject = useAppStore((state) => state.revealProject);
  const removeProject = useAppStore((state) => state.removeProject);

  const [query, setQuery] = useState("");

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) return projects;
    return projects.filter(
      (project) =>
        project.name.toLowerCase().includes(needle) ||
        project.description.toLowerCase().includes(needle),
    );
  }, [projects, query]);

  return (
    <div className="screen">
      <header className="screen__header">
        <div>
          <p className="eyebrow">Library</p>
          <h1>Projects</h1>
          <p className="screen__subtitle">
            Every project keeps its media references, analysis and exports in a
            predictable folder.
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

      {projects.length > 0 ? (
        <div className="library-stats" aria-label="Library totals">
          <div className="library-stat">
            <span>Projects</span>
            <strong>{projects.length}</strong>
          </div>
          <div className="library-stat">
            <span>Media files</span>
            <strong>
              {projects.reduce((total, project) => total + project.mediaCount, 0)}
            </strong>
          </div>
          <div className="library-stat">
            <span>Clips</span>
            <strong>
              {projects.reduce((total, project) => total + project.clipCount, 0)}
            </strong>
          </div>
          <div className="library-stat">
            <span>Analysis jobs</span>
            <strong>
              {projects.reduce(
                (total, project) => total + project.analysisJobCount,
                0,
              )}
            </strong>
          </div>
        </div>
      ) : null}

      {projects.length > 0 ? (
        <div className="toolbar">
          <div className="search">
            <Search size={16} aria-hidden="true" />
            <input
              className="search__input"
              type="search"
              placeholder="Search projects"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              aria-label="Search projects"
            />
          </div>
          <span className="toolbar__count">
            {filtered.length} of {projects.length} project
            {projects.length === 1 ? "" : "s"}
          </span>
          <Button
            variant="ghost"
            size="sm"
            icon={<RefreshCw size={15} />}
            onClick={() => void loadProjects()}
            loading={projectsState === "loading"}
          >
            Refresh
          </Button>
        </div>
      ) : null}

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
      ) : null}

      {projectsState === "loading" && projects.length === 0 ? (
        <div className="project-grid">
          <div className="skeleton skeleton--card" />
          <div className="skeleton skeleton--card" />
          <div className="skeleton skeleton--card" />
        </div>
      ) : filtered.length > 0 ? (
        <div className="project-grid">
          {filtered.map((project) => (
            <ProjectCard
              key={project.id}
              project={project}
              onOpen={(id) => void openProject(id)}
              onReveal={(id) => void revealProject(id)}
              onDelete={removeProject}
            />
          ))}
          <button
            type="button"
            className="project-tile-add"
            onClick={openCreateModal}
          >
            <Plus size={22} aria-hidden="true" />
            <span>New project</span>
          </button>
        </div>
      ) : projects.length > 0 ? (
        <Card className="empty-card">
          <EmptyState
            icon={<Search size={22} />}
            title="No matching projects"
            description={`Nothing matches “${query.trim()}”. Try a different name or clear the search.`}
            action={
              <Button variant="secondary" onClick={() => setQuery("")}>
                Clear search
              </Button>
            }
          />
        </Card>
      ) : (
        <Card className="empty-card">
          <EmptyState
            icon={<FolderKanban size={22} />}
            title="Your library is empty"
            description="Create a project before importing media. Each project gets its own folder for analysis data and exports."
            action={
              <Button
                variant="primary"
                icon={<Plus size={16} />}
                onClick={openCreateModal}
              >
                Create a project
              </Button>
            }
          />
        </Card>
      )}
    </div>
  );
}
