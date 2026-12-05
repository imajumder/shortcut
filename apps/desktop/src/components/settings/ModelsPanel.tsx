import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { CheckCircle2, Download, RefreshCw, Trash2 } from "lucide-react";
import { api, toApiError } from "../../services/api";
import { useAppStore } from "../../stores/appStore";
import type { ModelStatus } from "../../types";
import { formatBytes } from "../../utils/format";
import { Button } from "../common/Button";
import { Card } from "../common/Card";

function mergeModel(current: ModelStatus[], next: ModelStatus): ModelStatus[] {
  return [...current.filter((model) => model.id !== next.id), next].sort((a, b) =>
    a.id.localeCompare(b.id),
  );
}

function modelBadge(model: ModelStatus): { className: string; label: string } {
  if (model.installed) {
    return { className: "job-badge--completed", label: "Installed" };
  }
  if (model.installing) {
    return {
      className: "job-badge--running",
      label: model.stage ? model.stage : "Installing",
    };
  }
  if (model.error || model.stage === "failed") {
    return { className: "job-badge--failed", label: "Failed" };
  }
  if (model.stage === "cancelled") {
    return { className: "job-badge--cancelled", label: "Cancelled" };
  }
  return { className: "job-badge--queued", label: "Not installed" };
}

/**
 * Speech-model manager. Downloads are pinned and checksum-verified by the Rust
 * core; this panel only displays the real status and offers the actions.
 */
export function ModelsPanel() {
  const pushToast = useAppStore((state) => state.pushToast);
  const [models, setModels] = useState<ModelStatus[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setModels(await api.listModels());
    } catch (loadError) {
      setError(toApiError(loadError).message);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    let active = true;

    // Initial fetch outside the synchronous effect body: state is only set
    // from promise callbacks (see react-hooks/set-state-in-effect).
    api.listModels().then(
      (models) => {
        if (!active) return;
        setModels(models);
        setLoading(false);
      },
      (loadError: unknown) => {
        if (!active) return;
        setError(toApiError(loadError).message);
        setLoading(false);
      },
    );

    let unlisten: (() => void) | undefined;
    let disposed = false;
    void listen<ModelStatus>("model://updated", (event) => {
      setModels((current) => mergeModel(current, event.payload));
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });

    return () => {
      active = false;
      disposed = true;
      unlisten?.();
    };
  }, []);

  const act = async (modelId: string, action: () => Promise<ModelStatus>) => {
    setBusy(modelId);
    try {
      const status = await action();
      setModels((current) => mergeModel(current, status));
    } catch (actionError) {
      pushToast({
        kind: "error",
        title: "Model action failed",
        detail: toApiError(actionError).message,
      });
    } finally {
      setBusy(null);
    }
  };

  return (
    <Card className="panel settings-span-2">
      <div className="panel__header">
        <div className="panel__title">
          <Download size={18} />
          <h2>Speech models</h2>
        </div>
        <Button
          variant="secondary"
          size="sm"
          icon={<RefreshCw size={14} />}
          loading={loading}
          onClick={() => void load()}
        >
          Refresh
        </Button>
      </div>

      {error ? <p className="notice notice--error notice--inline">{error}</p> : null}

      <div className="models-list">
        {models.map((model) => {
          const badge = modelBadge(model);
          const percent = Math.round(model.progress * 100);
          const working = busy === model.id;
          return (
            <div className="model-row" key={model.id}>
              <div className="model-row__main">
                <div className="model-row__title">
                  <strong>
                    Whisper {model.name} <span>v{model.version}</span>
                  </strong>
                  <span className={`job-badge ${badge.className}`}>
                    {model.installed ? <CheckCircle2 size={11} /> : null}
                    {badge.label}
                  </span>
                </div>
                <span className="model-row__meta">
                  {formatBytes(model.totalBytes)} · {model.license} license ·
                  downloaded from huggingface.co
                </span>

                {model.installing ? (
                  <div
                    className="progress"
                    role="progressbar"
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={percent}
                    aria-label="Model download progress"
                  >
                    <div
                      className="progress__bar"
                      style={{ width: `${percent}%` }}
                    />
                  </div>
                ) : null}

                {model.error ? (
                  <span className="job-status__error">{model.error}</span>
                ) : null}
              </div>

              <div className="model-row__actions">
                {model.installing ? (
                  <Button
                    variant="danger"
                    size="sm"
                    loading={working}
                    onClick={() =>
                      void act(model.id, () => api.cancelModelInstall(model.id))
                    }
                  >
                    Cancel
                  </Button>
                ) : model.installed ? (
                  <Button
                    variant="ghost"
                    size="sm"
                    icon={<Trash2 size={14} />}
                    loading={working}
                    onClick={() => void act(model.id, () => api.removeModel(model.id))}
                  >
                    Remove
                  </Button>
                ) : (
                  <Button
                    variant="primary"
                    size="sm"
                    icon={<Download size={14} />}
                    loading={working}
                    onClick={() => void act(model.id, () => api.installModel(model.id))}
                  >
                    Install
                  </Button>
                )}
              </div>
            </div>
          );
        })}
        {models.length === 0 && !loading && !error ? (
          <p className="panel__text">No models are defined.</p>
        ) : null}
      </div>

      <p className="panel__text panel__text--fine">
        Downloads are HTTPS-only, pinned by SHA-256 and activated atomically.
        Model files are data, never executed. Transcription needs the Whisper
        tiny model installed here.
      </p>
    </Card>
  );
}
