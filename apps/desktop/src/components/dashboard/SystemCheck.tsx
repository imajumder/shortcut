import { useCallback, useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import { api, toApiError } from "../../services/api";
import { useAppStore } from "../../stores/appStore";
import { formatBytes } from "../../utils/format";
import type {
  LlmStatus,
  MediaCapabilities,
  ModelPreferences,
  TranscriptionStatus,
} from "../../types";
import { Button } from "../common/Button";
import { Card } from "../common/Card";

/** FFmpeg reports a whole banner line; the UI only needs the version. */
function shortFfmpeg(raw: string | null | undefined): string {
  if (!raw) return "FFmpeg";
  const match = raw.match(/version\s+(\S+)/i);
  const version = (match?.[1] ?? raw).replace(/^n/i, "").split("-")[0];
  return version ? `FFmpeg ${version}` : "FFmpeg";
}

type Row = {
  key: string;
  label: string;
  value: string;
  detail?: string;
  state: "ok" | "warn" | "off";
  action?: { label: string; onClick: () => void };
};

/**
 * One honest read-out of everything the app needs to work: the engine, the
 * media tools, the installed models, and what this PC can realistically run.
 * Values come from the same backend calls the analysis jobs use, so a green
 * row here means the matching job can actually start.
 */
export function SystemCheck() {
  const backend = useAppStore((state) => state.backend);
  const backendError = useAppStore((state) => state.backendError);
  const refreshBackend = useAppStore((state) => state.refreshBackend);
  const setView = useAppStore((state) => state.setView);

  const [media, setMedia] = useState<MediaCapabilities | null>(null);
  const [speech, setSpeech] = useState<TranscriptionStatus | null>(null);
  const [ranking, setRanking] = useState<LlmStatus | null>(null);
  const [prefs, setPrefs] = useState<ModelPreferences | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const probe = () =>
    Promise.allSettled([
      api.getMediaCapabilities(),
      api.getTranscriptionStatus(),
      api.getLlmStatus(),
      api.getModelPreferences(),
    ]);

  const apply = useCallback(
    (
      results: Awaited<ReturnType<typeof probe>>,
    ) => {
      const [mediaResult, speechResult, rankingResult, prefsResult] = results;
      if (mediaResult.status === "fulfilled") setMedia(mediaResult.value);
      if (speechResult.status === "fulfilled") setSpeech(speechResult.value);
      if (rankingResult.status === "fulfilled") setRanking(rankingResult.value);
      if (prefsResult.status === "fulfilled") setPrefs(prefsResult.value);
      const failure = results.find((result) => result.status === "rejected");
      setError(
        failure && failure.status === "rejected"
          ? toApiError(failure.reason).message
          : null,
      );
    },
    [],
  );

  // State is only written from promise callbacks, never in the effect body.
  useEffect(() => {
    let active = true;
    void probe().then((results) => {
      if (active) apply(results);
    });
    return () => {
      active = false;
    };
  }, [apply, backend?.state]);

  const refresh = useCallback(() => {
    setBusy(true);
    void probe()
      .then(apply)
      .finally(() => setBusy(false));
  }, [apply]);

  const engineOnline = backend?.state === "online";
  const hardware = prefs?.hardware ?? null;

  const rows: Row[] = [
    {
      key: "engine",
      label: "AI engine",
      value: engineOnline ? "Online" : backend?.state ?? "Starting",
      detail: engineOnline
        ? `v${backend?.engineVersion ?? "—"}`
        : backendError ?? backend?.message ?? "Waiting for the local engine to answer.",
      state: engineOnline ? "ok" : "off",
      action: { label: "Retry", onClick: () => void refreshBackend() },
    },
    {
      key: "media",
      label: "Media tools",
      value: media === null ? "Checking" : media.available ? "Ready" : "Missing",
      detail:
        media === null
          ? undefined
          : media.available
            ? `${shortFfmpeg(media.ffmpegVersion)}${media.h264Mf ? " · hardware H.264" : ""}`
            : media.error ?? "FFmpeg could not be found.",
      state: media === null ? "warn" : media.available ? "ok" : "off",
    },
    {
      key: "speech",
      label: "Speech model",
      value:
        speech === null
          ? "Checking"
          : speech.available
            ? speech.modelName
            : "Not installed",
      detail: speech?.available ? "Transcription is ready." : speech?.reason ?? undefined,
      state: speech === null ? "warn" : speech.available ? "ok" : "warn",
      action: { label: "Models", onClick: () => setView("settings") },
    },
    {
      key: "ranking",
      label: "Highlight ranking",
      value:
        ranking === null ? "Checking" : ranking.available ? ranking.modelName : "Not installed",
      detail: ranking?.available
        ? ranking.rankingEnabled
          ? "The local model can re-order highlights."
          : "Installed, but local ranking is turned off in Settings."
        : ranking?.reason ?? undefined,
      state: ranking === null ? "warn" : ranking.available ? "ok" : "warn",
      action: { label: "Models", onClick: () => setView("settings") },
    },
    {
      key: "gpu",
      label: "Graphics",
      value:
        hardware === null
          ? "Checking"
          : hardware.cudaAvailable
            ? hardware.gpus[0]?.name ?? "CUDA GPU"
            : "CPU only",
      detail:
        hardware === null
          ? undefined
          : hardware.cudaAvailable
            ? `${formatBytes(hardware.gpuVramMb * 1024 * 1024)} VRAM · CUDA available`
            : "No CUDA GPU detected. Transcription and ranking run on the CPU.",
      state: hardware === null ? "warn" : "ok",
    },
    {
      key: "memory",
      label: "Memory",
      value: hardware === null ? "Checking" : `${formatBytes(hardware.totalRamMb * 1024 * 1024)} RAM`,
      detail: hardware === null ? undefined : `${hardware.cpuBrand || "CPU"} · ${hardware.physicalCores} cores`,
      state: "ok",
    },
  ];

  return (
    <Card className="panel system-check">
      <div className="section-header section-header--compact">
        <h2>System check</h2>
        <Button
          variant="ghost"
          size="sm"
          icon={<RefreshCw size={14} />}
          onClick={() => void refresh()}
          disabled={busy}
        >
          Re-check
        </Button>
      </div>

      <ul className="system-check__list">
        {rows.map((row) => (
          <li key={row.key} className="system-check__row">
            <span className={`system-check__dot system-check__dot--${row.state}`} aria-hidden="true" />
            <span className="system-check__label">{row.label}</span>
            <span className="system-check__value">{row.value}</span>
            <span className="system-check__detail">{row.detail}</span>
            {row.action ? (
              <button type="button" className="link-button" onClick={row.action.onClick}>
                {row.action.label}
              </button>
            ) : (
              <span />
            )}
          </li>
        ))}
      </ul>

      {error ? <p className="system-check__error">{error}</p> : null}
    </Card>
  );
}
