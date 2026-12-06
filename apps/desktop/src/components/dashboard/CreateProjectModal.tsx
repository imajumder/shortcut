import { useCallback, useMemo, useState, type FormEvent } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, Plus } from "lucide-react";
import { useAppStore } from "../../stores/appStore";
import { Button } from "../common/Button";
import { Modal } from "../common/Modal";

export function CreateProjectModal() {
  const openModal = useAppStore((state) => state.createModalOpen);
  const closeModal = useAppStore((state) => state.closeCreateModal);
  const createProject = useAppStore((state) => state.createProject);
  const projectsRoot = useAppStore((state) => state.appInfo?.projectsRoot);

  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [parentDirectory, setParentDirectory] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const effectiveParent = useMemo(
    () => parentDirectory ?? projectsRoot ?? "Documents/ClipForgeProjects",
    [parentDirectory, projectsRoot],
  );

  const reset = useCallback(() => {
    setName("");
    setDescription("");
    setParentDirectory(null);
    setError(null);
    setSubmitting(false);
  }, []);

  const handleClose = useCallback(() => {
    if (submitting) return;
    reset();
    closeModal();
  }, [submitting, closeModal, reset]);

  const chooseFolder = async () => {
    setError(null);
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Choose where to create the project folder",
      });
      if (typeof selected === "string") {
        setParentDirectory(selected);
      }
    } catch (dialogError) {
      setError(
        dialogError instanceof Error
          ? dialogError.message
          : "Could not open the folder picker.",
      );
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const trimmed = name.trim();

    if (trimmed.length === 0) {
      setError("Give the project a name first.");
      return;
    }
    if (trimmed.length > 80) {
      setError("Project names must be 80 characters or fewer.");
      return;
    }

    setSubmitting(true);
    setError(null);
    const created = await createProject({
      name: trimmed,
      description: description.trim() || undefined,
      parentDirectory: parentDirectory ?? undefined,
    });
    setSubmitting(false);

    if (created) {
      reset();
      closeModal();
    } else {
      setError("The project could not be created. Check the notification for details.");
    }
  };

  return (
    <Modal
      open={openModal}
      title="New project"
      description="A project keeps media references, analysis data and exports together in one folder."
      onClose={handleClose}
      footer={
        <>
          <Button variant="ghost" onClick={handleClose} disabled={submitting}>
            Cancel
          </Button>
          <Button
            variant="primary"
            icon={<Plus size={16} />}
            loading={submitting}
            form="create-project-form"
            type="submit"
          >
            Create project
          </Button>
        </>
      }
    >
      <form id="create-project-form" onSubmit={handleSubmit} className="form">
        <label className="field">
          <span className="field__label">Project name</span>
          <input
            className="input"
            data-autofocus
            autoFocus
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="e.g. Podcast Episode 42"
            maxLength={80}
            autoComplete="off"
            disabled={submitting}
            required
          />
        </label>

        <label className="field">
          <span className="field__label">Description <span className="field__hint">optional</span></span>
          <textarea
            className="input input--textarea"
            value={description}
            onChange={(event) => setDescription(event.target.value)}
            placeholder="What is this project about?"
            rows={3}
            maxLength={500}
            disabled={submitting}
          />
        </label>

        <div className="field">
          <span className="field__label">Location</span>
          <div className="path-picker">
            <div className="path-picker__value" title={effectiveParent}>
              {effectiveParent}
            </div>
            <Button
              variant="secondary"
              size="sm"
              icon={<FolderOpen size={15} />}
              onClick={chooseFolder}
              disabled={submitting}
            >
              Change
            </Button>
          </div>
          <span className="field__hint">
            A folder with the project name is created inside this location.
          </span>
        </div>

        {error ? (
          <p className="form__error" role="alert">
            {error}
          </p>
        ) : null}
      </form>
    </Modal>
  );
}
