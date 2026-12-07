import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { CheckCircle2, Download, RefreshCw, Trash2 } from "lucide-react";
import { api, toApiError } from "../../services/api";
import { useAppStore } from "../../stores/appStore";
import type {
  CompatibilityRating,
  ModelCompatibility,
  ModelPreferences,
  ModelStatus,
} from "../../types";
import { formatBytes } from "../../utils/format";
import { Button } from "../common/Button";
import { Card } from "../common/Card";
import { Modal } from "../common/Modal";

const OLLAMA_PREFIX = "ollama:";

const RATING_LABEL: Record<CompatibilityRating, string> = {
  excellent: "Excellent fit",
  good: "Good fit",
  marginal: "Will be slow",
  insufficient: "Not enough memory",
};

function statusBadge(model: ModelStatus): { className: string; label: string } {
  if (model.installed) return { className: "job-badge--completed", label: "Installed" };
  if (model.installing) {
    return { className: "job-badge--running", label: model.stage ?? "Installing" };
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
 * Model selection. The catalog is grouped by where the weights come from
 * (Whisper on Hugging Face, GGUF rankers on Hugging Face, and any model the
 * user already runs in Ollama). Every row shows what the model costs and what
 * this PC is rated for, so a low-spec machine is never pushed into a model it
 * cannot run.
 */
export function ModelsPanel() {
  const pushToast = useAppStore((state) => state.pushToast);
  // The catalog is loaded during the boot sequence (appStore.initialize), so
  // this panel renders real rows immediately instead of a spinner.
  const models = useAppStore((state) => state.models);
  const modelsState = useAppStore((state) => state.modelsState);
  const modelsError = useAppStore((state) => state.modelsError);
  const loadModels = useAppStore((state) => state.loadModels);
  const mergeModelStatus = useAppStore((state) => state.mergeModelStatus);
  // The system check already read the preferences at launch; use that snapshot
  // until a fresh read arrives.
  const [prefs, setPrefs] = useState<ModelPreferences | null>(
    () => useAppStore.getState().systemCheck?.prefs ?? null,
  );
  const loading = modelsState === "loading";
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [gpuWarning, setGpuWarning] = useState(false);
  const [customModel, setCustomModel] = useState("");

  const loadPrefs = useCallback(async () => {
    try {
      const nextPrefs = await api.getModelPreferences();
      setPrefs(nextPrefs);
      setError(null);
    } catch (loadError) {
      setError(toApiError(loadError).message);
    }
  }, []);

  const refresh = useCallback(() => {
    void loadModels();
    void loadPrefs();
  }, [loadModels, loadPrefs]);

  // Initial read lives in the promise callbacks so mount never sets state
  // synchronously.
  useEffect(() => {
    let active = true;
    if (useAppStore.getState().models.length === 0) void loadModels();
    if (!useAppStore.getState().systemCheck?.prefs) {
      api.getModelPreferences().then(
        (nextPrefs) => {
          if (active) setPrefs(nextPrefs);
        },
        (loadError: unknown) => {
          if (active) setError(toApiError(loadError).message);
        },
      );
    }

    let unlisten: (() => void) | undefined;
    let disposed = false;
    void listen<ModelStatus>("model://updated", (event) => {
      mergeModelStatus(event.payload);
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });

    return () => {
      active = false;
      disposed = true;
      unlisten?.();
    };
  }, [loadModels, mergeModelStatus]);

  const ratings = useMemo(() => {
    const map = new Map<string, ModelCompatibility>();
    for (const rating of prefs?.compatibility ?? []) map.set(rating.modelId, rating);
    return map;
  }, [prefs]);

  const act = async (modelId: string, action: () => Promise<ModelStatus>) => {
    setBusy(modelId);
    try {
      const status = await action();
      mergeModelStatus(status);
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

  const choose = async (
    choice: string,
    setter: (modelId: string) => Promise<void>,
    update: (current: ModelPreferences) => ModelPreferences,
  ) => {
    setBusy(choice);
    try {
      await setter(choice);
      setPrefs((current) => (current ? update(current) : current));
    } catch (chooseError) {
      pushToast({
        kind: "error",
        title: "Could not switch model",
        detail: toApiError(chooseError).message,
      });
    } finally {
      setBusy(null);
    }
  };

  const applyGpu = async (enabled: boolean) => {
    setGpuWarning(false);
    try {
      await api.setUseGpu(enabled);
      setPrefs((current) => (current ? { ...current, useGpu: enabled } : current));
      pushToast({
        kind: "info",
        title: enabled ? "GPU acceleration on" : "CPU processing",
        detail: enabled
          ? "Transcription will use the GPU where the runtime supports it."
          : "Transcription and ranking will run on the CPU.",
      });
    } catch (gpuError) {
      pushToast({
        kind: "error",
        title: "Could not change the processor",
        detail: toApiError(gpuError).message,
      });
    }
  };

  const hardware = prefs?.hardware;
  const cudaReady = hardware?.cudaAvailable ?? false;
  const weakChoices = useMemo(() => {
    if (!prefs) return [] as Array<{ label: string; rating: ModelCompatibility }>;
    const chosen = [prefs.speechModelId, prefs.rankerModelId];
    return chosen
      .map((id) => {
        const rating = ratings.get(id);
        const model = models.find((entry) => entry.id === id);
        if (!rating || !model) return null;
        if (rating.rating !== "insufficient" && rating.rating !== "marginal") return null;
        return { label: model.label, rating };
      })
      .filter((entry): entry is { label: string; rating: ModelCompatibility } => entry !== null);
  }, [prefs, ratings, models]);
  // Smallest first: the list doubles as "what will this PC run comfortably".
  const byFootprint = (a: ModelStatus, b: ModelStatus) => a.totalBytes - b.totalBytes;
  const speechModels = models.filter((model) => model.category === "speech").sort(byFootprint);
  const rankerModels = models.filter((model) => model.category === "ranker").sort(byFootprint);
  const ollama = prefs?.ollama;
  const selectedRanker = prefs?.rankerModelId ?? "";

  const renderModel = (model: ModelStatus, kind: "speech" | "ranker") => {
    const badge = statusBadge(model);
    const rating = ratings.get(model.id);
    const percent = Math.round(model.progress * 100);
    const selected =
      kind === "speech"
        ? prefs?.speechModelId === model.id
        : selectedRanker === model.id;
    const working = busy === model.id;

    return (
      <div
        className={`model-row ${selected ? "model-row--selected" : ""}`.trim()}
        key={model.id}
      >
        <button
          type="button"
          role="radio"
          aria-checked={selected}
          className="model-row__choice"
          onClick={() =>
            kind === "speech"
              ? void choose(model.id, api.setSpeechModel, (current) => ({
                  ...current,
                  speechModelId: model.id,
                }))
              : void choose(model.id, api.setRankerModel, (current) => ({
                  ...current,
                  rankerModelId: model.id,
                }))
          }
          title={selected ? "Selected" : "Use this model"}
        >
          <span className={`model-row__radio ${selected ? "is-on" : ""}`.trim()} />
        </button>

        <div className="model-row__main">
          <div className="model-row__title">
            <strong>{model.label}</strong>
            <span className={`job-badge ${badge.className}`}>
              {model.installed ? <CheckCircle2 size={11} /> : null}
              {badge.label}
            </span>
            {rating ? (
              <span
                className={`compat compat--${rating.rating}`}
                title={rating.reasons.join(" ") || RATING_LABEL[rating.rating]}
              >
                {RATING_LABEL[rating.rating]} · {rating.score}/100
              </span>
            ) : null}
          </div>
          <p className="model-row__description">{model.description}</p>
          <span className="model-row__meta">
            {formatBytes(model.totalBytes)} download · needs {formatBytes(model.requirements.minRamMb * 1024 * 1024)} RAM
            {model.requirements.recommendedRamMb > model.requirements.minRamMb
              ? ` (${formatBytes(model.requirements.recommendedRamMb * 1024 * 1024)} recommended)`
              : ""}
            {model.requirements.vramMb > 0
              ? ` · ${formatBytes(model.requirements.vramMb * 1024 * 1024)} VRAM on GPU`
              : ""}
            {` · ${model.license}`}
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
              <div className="progress__bar" style={{ width: `${percent}%` }} />
            </div>
          ) : null}

          {model.error ? <span className="job-status__error">{model.error}</span> : null}
        </div>

        <div className="model-row__actions">
          {model.installing ? (
            <Button
              variant="danger"
              size="sm"
              loading={working}
              onClick={() => void act(model.id, () => api.cancelModelInstall(model.id))}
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
              variant={selected ? "primary" : "secondary"}
              size="sm"
              icon={<Download size={14} />}
              loading={working}
              onClick={() => void act(model.id, () => api.installModel(model.id))}
            >
              Download
            </Button>
          )}
        </div>
      </div>
    );
  };

  return (
    <Card className="panel">
      <div className="panel__header">
        <div className="panel__title">
          <Download size={18} />
          <h2>Models</h2>
        </div>
        <Button
          variant="secondary"
          size="sm"
          icon={<RefreshCw size={14} />}
          loading={loading}
          onClick={refresh}
        >
          Refresh
        </Button>
      </div>

      {error ?? modelsError ? (
        <p className="notice notice--error notice--inline">
          {error ?? modelsError}
        </p>
      ) : null}

      <div className="hardware-bar">
        <div className="hardware-bar__item">
          <span className="hardware-bar__label">Processor</span>
          <strong>{hardware?.cpuBrand || "Unknown CPU"}</strong>
        </div>
        <div className="hardware-bar__item">
          <span className="hardware-bar__label">Memory</span>
          <strong>
            {hardware
              ? `${formatBytes(hardware.totalRamMb * 1024 * 1024)} (${formatBytes(hardware.availableRamMb * 1024 * 1024)} free)`
              : "—"}
          </strong>
        </div>
        <div className="hardware-bar__item">
          <span className="hardware-bar__label">Graphics</span>
          <strong>
            {hardware?.cudaAvailable
              ? `${hardware.gpus[0]?.name ?? "GPU"} · ${formatBytes(hardware.gpuVramMb * 1024 * 1024)}`
              : "No CUDA GPU"}
          </strong>
        </div>
        <label className="switch">
          <input
            type="checkbox"
            checked={prefs?.useGpu ?? false}
            onChange={(event) => {
              const next = event.target.checked;
              if (next && !cudaReady) {
                setGpuWarning(true);
                return;
              }
              void applyGpu(next);
            }}
          />
          <span className="switch__track" aria-hidden="true">
            <span className="switch__thumb" />
          </span>
          <span className="switch__label">Use GPU</span>
        </label>
      </div>

      {weakChoices.length > 0 ? (
        <div className="notice notice--warning notice--inline">
          <div>
            {weakChoices.map((entry) => (
              <p key={entry.label}>
                <strong>{entry.label}</strong> —{" "}
                {entry.rating.reasons[0] ?? "This model does not fit this PC."}
              </p>
            ))}
          </div>
        </div>
      ) : null}

      {!cudaReady ? (
        <p className="notice notice--warning notice--inline">
          This PC has no CUDA-capable GPU, so GPU acceleration is not
          recommended. Keep CPU processing: models are chosen to run well on the
          processor.
        </p>
      ) : null}

      <h3 className="model-category">Speech recognition</h3>
      <p className="panel__text">
        Whisper models from Hugging Face, smallest first. Larger models are more
        accurate and slower; the badge rates the fit for this PC.
      </p>
      <div className="models-list" role="radiogroup" aria-label="Speech models">
        {speechModels.map((model) => renderModel(model, "speech"))}
      </div>

      <h3 className="model-category">Highlight ranking</h3>
      <p className="panel__text">
        A local chat model that re-orders highlights by how interesting they
        are. Optional: without it highlights are ranked by the built-in scoring.
      </p>
      <div className="models-list" role="radiogroup" aria-label="Ranking models">
        {rankerModels.map((model) => renderModel(model, "ranker"))}
      </div>

      <h3 className="model-category">Ollama</h3>
      <p className="panel__text">
        Already running Ollama? Any model you have pulled can rank highlights.
        Shortcut never downloads or starts Ollama for you.
      </p>
      {ollama?.available ? (
        <div className="models-list" role="radiogroup" aria-label="Ollama models">
          {ollama.models.map((model) => {
            const choice = `${OLLAMA_PREFIX}${model.name}`;
            const selected = selectedRanker === choice;
            return (
              <div
                key={choice}
                className={`model-row ${selected ? "model-row--selected" : ""}`.trim()}
              >
                <button
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  className="model-row__choice"
                  onClick={() =>
                    void choose(choice, api.setRankerModel, (current) => ({
                      ...current,
                      rankerModelId: choice,
                    }))
                  }
                >
                  <span className={`model-row__radio ${selected ? "is-on" : ""}`.trim()} />
                </button>
                <div className="model-row__main">
                  <div className="model-row__title">
                    <strong>{model.name}</strong>
                    <span className="job-badge job-badge--completed">
                      <CheckCircle2 size={11} />
                      In Ollama
                    </span>
                  </div>
                  <span className="model-row__meta">
                    {formatBytes(model.sizeBytes)} on disk
                    {model.parameterSize ? ` · ${model.parameterSize} parameters` : ""}
                  </span>
                </div>
                <div className="model-row__actions" />
              </div>
            );
          })}
          {ollama.models.length === 0 ? (
            <p className="panel__text">
              Ollama is running but has no models yet. Pull one with
              {" "}
              <code>ollama pull qwen2.5:3b</code>.
            </p>
          ) : null}
        </div>
      ) : (
        <p className="notice notice--info notice--inline">
          {ollama?.message ?? "Ollama was not detected on this PC."}
        </p>
      )}

      <div className="model-custom">
        <label htmlFor="ollama-custom">Or type an Ollama model name</label>
        <div className="model-custom__row">
          <input
            id="ollama-custom"
            className="input"
            placeholder="qwen2.5:7b-instruct"
            value={customModel}
            onChange={(event) => setCustomModel(event.target.value)}
          />
          <Button
            variant="secondary"
            size="sm"
            disabled={customModel.trim().length === 0}
            loading={busy === `${OLLAMA_PREFIX}${customModel.trim()}`}
            onClick={() =>
              void choose(`${OLLAMA_PREFIX}${customModel.trim()}`, api.setRankerModel, (current) => ({
                ...current,
                rankerModelId: `${OLLAMA_PREFIX}${customModel.trim()}`,
              }))
            }
          >
            Use model
          </Button>
        </div>
        <p className="panel__text panel__text--fine">
          The model must already be pulled in Ollama on this PC.
        </p>
      </div>

      <p className="panel__text panel__text--fine">
        Downloads are HTTPS-only, pinned by SHA-256 and activated atomically.
        Model files are data, never executed.
      </p>

      <Modal
        open={gpuWarning}
        title="This PC has no CUDA GPU"
        description="GPU acceleration needs an NVIDIA GPU with the CUDA runtime. Without one, the models run on the processor — slower, but they work."
        onClose={() => setGpuWarning(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setGpuWarning(false)}>
              Keep CPU
            </Button>
            <Button variant="danger" onClick={() => void applyGpu(true)}>
              Turn GPU on anyway
            </Button>
          </>
        }
      >
        <p className="text-muted">
          Recommended: stay on CPU. The processor path is tested and stable; the
          GPU path falls back to the CPU when the runtime is missing.
        </p>
      </Modal>
    </Card>
  );
}
