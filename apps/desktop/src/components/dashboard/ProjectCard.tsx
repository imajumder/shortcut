import { ArrowRight, FolderOpen, Film } from "lucide-react";
import type { Project } from "../../types";
import { formatRelative, pluralize } from "../../utils/format";
import { Button } from "../common/Button";

interface ProjectCardProps {
  project: Project;
  onOpen: (projectId: string) => void;
  onReveal: (projectId: string) => void;
}

export function ProjectCard({ project, onOpen, onReveal }: ProjectCardProps) {
  return (
    <article className="project-card">
      <div className="project-card__top">
        <div className="project-card__icon" aria-hidden="true">
          <Film size={18} />
        </div>
        <span className="project-card__time">
          {formatRelative(project.updatedAt)}
        </span>
      </div>

      <div className="project-card__body">
        <h3 title={project.name}>{project.name}</h3>
        <p>{project.description || "No description yet."}</p>
      </div>

      <dl className="project-card__meta">
        <div>
          <dt>Media</dt>
          <dd>{project.mediaCount}</dd>
        </div>
        <div>
          <dt>Clips</dt>
          <dd>{project.clipCount}</dd>
        </div>
        <div>
          <dt>Jobs</dt>
          <dd>{project.analysisJobCount}</dd>
        </div>
      </dl>

      <div className="project-card__path" title={project.directory}>
        {project.directory}
      </div>

      <footer className="project-card__footer">
        <span className="project-card__count">
          {pluralize(project.mediaCount, "media file")}
        </span>
        <div className="project-card__actions">
          <Button
            variant="ghost"
            size="sm"
            aria-label={`Open folder for ${project.name}`}
            title="Open project folder"
            icon={<FolderOpen size={15} />}
            onClick={() => onReveal(project.id)}
          />
          <Button
            variant="primary"
            size="sm"
            iconRight={<ArrowRight size={15} />}
            onClick={() => onOpen(project.id)}
          >
            Open
          </Button>
        </div>
      </footer>
    </article>
  );
}
