import { useState } from "react";
import { ArrowRight, FolderOpen, Film, Trash2 } from "lucide-react";
import type { Project } from "../../types";
import { formatRelative, pluralize } from "../../utils/format";
import { Button } from "../common/Button";
import { Modal } from "../common/Modal";

interface ProjectCardProps {
  project: Project;
  onOpen: (projectId: string) => void;
  onReveal: (projectId: string) => void;
  onDelete: (projectId: string, deleteFiles: boolean) => Promise<boolean>;
}

export function ProjectCard({
  project,
  onOpen,
  onReveal,
  onDelete,
}: ProjectCardProps) {
  const [confirming, setConfirming] = useState(false);
  const [deleteFiles, setDeleteFiles] = useState(true);
  const [busy, setBusy] = useState(false);

  const close = () => {
    if (busy) return;
    setConfirming(false);
  };

  const remove = async () => {
    setBusy(true);
    const deleted = await onDelete(project.id, deleteFiles);
    setBusy(false);
    if (deleted) setConfirming(false);
  };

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
            aria-label={`Delete ${project.name}`}
            title="Delete project"
            icon={<Trash2 size={15} />}
            onClick={() => setConfirming(true)}
          />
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

      <Modal
        open={confirming}
        title={`Delete "${project.name}"?`}
        description="Its media references, analysis, clips and exports are removed from the library."
        onClose={close}
        footer={
          <>
            <Button onClick={close} disabled={busy}>
              Cancel
            </Button>
            <Button
              variant="danger"
              icon={<Trash2 size={15} />}
              loading={busy}
              onClick={() => void remove()}
            >
              Delete project
            </Button>
          </>
        }
      >
        <label className="toggle-row">
          <input
            type="checkbox"
            className="toggle-row__input"
            checked={deleteFiles}
            onChange={(event) => setDeleteFiles(event.target.checked)}
          />
          <span className="toggle-row__text">
            <strong>Also move the project folder to the Recycle Bin</strong>
            <span>
              The folder is recoverable from the Recycle Bin. Source media you
              imported from elsewhere is never touched.
            </span>
          </span>
        </label>
        <code className="path-block">{project.directory}</code>
      </Modal>
    </article>
  );
}
