import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  CheckCircle2,
  Copy,
  Cpu,
  Database,
  Film,
  FolderOpen,
  Gauge,
  HardDrive,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  XCircle,
  Zap,
} from "lucide-react";
import { api, toApiError } from "../services/api";
import { useAppStore } from "../stores/appStore";
import type {
  AutomationSettings,
  BackendPing,
  MediaCapabilities,
  UpdateInfo,
} from "../types";
import { formatBytes } from "../utils/format";
import { Button } from "../components/common/Button";
import { Card } from "../components/common/Card";
import { StatusDot } from "../components/common/StatusDot";
import { ModelsPanel } from "../components/settings/ModelsPanel";

type SettingsSection = "models" | "health" | "automation" | "storage";

const SECTIONS: Array<{
  id: SettingsSection;
  label: string;
  icon: typeof Sparkles;
}> = [
  { id: "models", label: "Model Selection", icon: Sparkles },
  { id: "health", label: "Health Stats", icon: Activity },
  { id: "automation", label: "Automation", icon: Zap },
  { id: "storage", label: "Storage", icon: HardDrive },
];

/** FFmpeg prints a build banner; the version number is the useful part. */
function shortVersion(raw: string | null): string {
  if (!raw) return "—";
  const match = /version\s+([^\s-]+)/i.exec(raw);
  return match?.[1] ?? (raw.split("\n")[0] ?? raw).slice(0, 40);
}

function CopyPath({ value }: { value: string }) {
  const pushToast = useAppStore((state) => state.pushToast);
  const [copied, setCopied] = useState(false);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      pushToast({
        kind: "error",
        title: "Could not copy path",
        detail: "Clipboard access was denied.",
      });
    }
  };

  return (
    <div className="path-row">
      <code title={value}>{value}</code>
      <Button
        variant="ghost"
        size="sm"
        icon={copied ? <CheckCircle2 size={14} /> : <Copy size={14} />}
        onClick={() => void copy()}
        aria-label={`Copy path ${value}`}
      >
        {copied ? "Copied" : "Copy"}
      </Button>
    </div>
  );
}

export function Settings() {
  const appInfo = useAppStore((state) => state.appInfo);
  const capabilities = useAppStore((state) => state.capabilities);
  const capabilitiesState = useAppStore((state) => state.capabilitiesState);
  const capabilitiesError = useAppStore((state) => state.capabilitiesError);
  const loadCapabilities = useAppStore((state) => state.loadCapabilities);
  const backend = useAppStore((state) => state.backend);
  const backendError = useAppStore((state) => state.backendError);
  const refreshBackend = useAppStore((state) => state.refreshBackend);
  const revealAppPath = useAppStore((state) => state.revealAppPath);

  const llmStatus = useAppStore((state) => state.llmStatus);
  const loadLlmStatus = useAppStore((state) => state.loadLlmStatus);
  const setLlmRankingEnabled = useAppStore(
    (state) => state.setLlmRankingEnabled,
  );

  const automationSettings = useAppStore((state) => state.automationSettings);
  const loadAutomationSettings = useAppStore(
    (state) => state.loadAutomationSettings,
  );
  const saveAutomationSettings = useAppStore(
    (state) => state.saveAutomationSettings,
  );
  const clipOptions = useAppStore((state) => state.clipOptions);
  const loadClipOptions = useAppStore((state) => state.loadClipOptions);

  const [section, setSection] = useState<SettingsSection>("models");
  const [direction, setDirection] = useState<1 | -1>(1);

  const selectSection = (next: SettingsSection) => {
    if (next === section) return;
    const from = SECTIONS.findIndex((entry) => entry.id === section);
    const to = SECTIONS.findIndex((entry) => entry.id === next);
    setDirection(to > from ? 1 : -1);
    setSection(next);
  };

  // A local draft only exists after the user edits something; otherwise the
  // form always reflects the loaded settings.
  const [automationDraft, setAutomationDraft] =
    useState<AutomationSettings | null>(null);
  const automationForm =
    automationDraft ??
    automationSettings ?? {
      autoRunOnImport: true,
      autoExport: true,
      draftClips: 3,
      aspectRatio: "9:16",
      cropMode: "blur",
      minClipMs: 5_000,
      maxClipMs: 60_000,
    };

  const updateAutomation = (patch: Partial<AutomationSettings>) =>
    setAutomationDraft({ ...automationForm, ...patch });

  const saveAutomation = async () => {
    const saved = await saveAutomationSettings(automationForm);
    if (saved) setAutomationDraft(null);
  };

  useEffect(() => {
    void loadLlmStatus();
    void loadAutomationSettings();
    void loadClipOptions();
  }, [loadLlmStatus, loadAutomationSettings, loadClipOptions]);

  const [ping, setPing] = useState<BackendPing | null>(null);
  const [pinging, setPinging] = useState(false);
  const [pingError, setPingError] = useState<string | null>(null);

  // Update check: only when asked, and nothing about this machine is sent.
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateError, setUpdateError] = useState<string | null>(null);

  const checkUpdates = async () => {
    setCheckingUpdate(true);
    setUpdateError(null);
    try {
      setUpdateInfo(await api.checkForUpdates());
    } catch (updateCheckError) {
      setUpdateError(toApiError(updateCheckError).message);
    } finally {
      setCheckingUpdate(false);
    }
  };

  const [mediaCaps, setMediaCaps] = useState<MediaCapabilities | null>(null);
  const [mediaCapsLoading, setMediaCapsLoading] = useState(true);
  const [mediaCapsError, setMediaCapsError] = useState<string | null>(null);

  // Initial probe runs outside the synchronous effect body: state is only set
  // from the promise callbacks, which avoids cascading renders on mount.
  useEffect(() => {
    let active = true;
    api.getMediaCapabilities().then(
      (capabilities) => {
        if (!active) return;
        setMediaCaps(capabilities);
        setMediaCapsError(capabilities.available ? null : capabilities.error);
        setMediaCapsLoading(false);
      },
      (error: unknown) => {
        if (!active) return;
        setMediaCaps(null);
        setMediaCapsError(toApiError(error).message);
        setMediaCapsLoading(false);
      },
    );
    return () => {
      active = false;
    };
  }, []);

  const loadMediaCapabilities = useCallback(async () => {
    setMediaCapsLoading(true);
    setMediaCapsError(null);
    try {
      const capabilities = await api.getMediaCapabilities();
      setMediaCaps(capabilities);
      setMediaCapsError(capabilities.available ? null : capabilities.error);
    } catch (error) {
      setMediaCaps(null);
      setMediaCapsError(toApiError(error).message);
    } finally {
      setMediaCapsLoading(false);
    }
  }, []);

  const runHealthCheck = async () => {
    setPinging(true);
    setPingError(null);
    try {
      const result = await api.pingBackend();
      setPing(result);
      await refreshBackend();
    } catch (error) {
      setPing(null);
      setPingError(toApiError(error).message);
    } finally {
      setPinging(false);
    }
  };

  const installedPackages = ping
    ? Object.entries(ping.capabilities.packages).filter(([, installed]) => installed)
    : [];
  const missingPackages = ping
    ? Object.entries(ping.capabilities.packages).filter(([, installed]) => !installed)
    : [];

  return (
    <div className="screen">
      <header className="screen__header">
        <div>
          <p className="eyebrow">Preferences</p>
          <h1>Settings</h1>
          <p className="screen__subtitle">
            Models, health, automation and storage for this installation.
          </p>
        </div>
      </header>

      <div className="settings-layout">
        <nav className="settings-nav" aria-label="Settings sections">
          {SECTIONS.map((entry) => {
            const Icon = entry.icon;
            const active = entry.id === section;
            return (
              <button
                key={entry.id}
                type="button"
                className={`settings-nav__item ${active ? "is-active" : ""}`.trim()}
                aria-current={active ? "page" : undefined}
                onClick={() => selectSection(entry.id)}
              >
                <Icon size={16} aria-hidden="true" />
                <span>{entry.label}</span>
              </button>
            );
          })}
          <div className="settings-nav__meta">
            <strong>Shortcut {appInfo?.version ?? "0.2.0"}</strong>
            <span>
              {appInfo ? `${appInfo.osName} ${appInfo.osVersion}` : "Windows"} · MIT
            </span>
          </div>
        </nav>

        <div
          key={section}
          className={`settings-pane ${
            direction === 1 ? "settings-pane--forward" : "settings-pane--back"
          }`}
        >

          {section === "models" ? <ModelsPanel /> : null}
          {section === "health" ? (
            <>
              <Card className="panel">
                <div className="panel__header">
                  <div className="panel__title">
                    <Gauge size={18} />
                    <h2>Processing engine</h2>
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    icon={<RefreshCw size={14} />}
                    onClick={() => void runHealthCheck()}
                    loading={pinging}
                  >
                    Run health check
                  </Button>
                </div>

                <div className="engine-row">
                  <div>
                    <span className="field__label">Status</span>
                    <StatusDot state={backend?.state ?? "offline"} />
                  </div>
                  <div>
                    <span className="field__label">Engine version</span>
                    <strong>{ping?.engineVersion ?? backend?.engineVersion ?? "—"}</strong>
                  </div>
                  <div>
                    <span className="field__label">Process ID</span>
                    <strong>{backend?.pid ?? "—"}</strong>
                  </div>
                  <div>
                    <span className="field__label">Protocol</span>
                    <strong>{ping?.protocol ?? appInfo?.protocolVersion ?? "—"}</strong>
                  </div>
                </div>

                {backendError ? (
                  <p className="notice notice--error notice--inline">{backendError}</p>
                ) : null}
                {pingError ? (
                  <p className="notice notice--error notice--inline">{pingError}</p>
                ) : null}

                {ping ? (
                  <div className="health-result">
                    <div className="health-result__head">
                      <CheckCircle2 size={16} className="check-list__ok" />
                      <span>
                        Engine responded · Python {ping.pythonVersion} ·{" "}
                        {ping.capabilities.cpuCount} CPU cores
                      </span>
                    </div>
                    <div className="package-cols">
                      <div>
                        <span className="field__label">AI packages detected</span>
                        {installedPackages.length === 0 ? (
                          <p className="panel__text">
                            None yet. Speech and ranking models are installed
                            from Model Selection.
                          </p>
                        ) : (
                          <ul className="package-list">
                            {installedPackages.map(([name]) => (
                              <li key={name}>
                                <CheckCircle2 size={13} /> {name}
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>
                      <div>
                        <span className="field__label">Not installed</span>
                        <ul className="package-list package-list--muted">
                          {missingPackages.map(([name]) => (
                            <li key={name}>
                              <XCircle size={13} /> {name}
                            </li>
                          ))}
                        </ul>
                      </div>
                    </div>
                  </div>
                ) : (
                  <p className="panel__text">
                    The health check starts the local Python engine if needed
                    and verifies the JSONL protocol. It does not run AI
                    analysis.
                  </p>
                )}
              </Card>

              <Card className="panel">
                <div className="panel__header">
                  <div className="panel__title">
                    <Film size={18} />
                    <h2>Media engine</h2>
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    icon={<RefreshCw size={14} />}
                    onClick={() => void loadMediaCapabilities()}
                    loading={mediaCapsLoading}
                  >
                    Re-check
                  </Button>
                </div>

                {mediaCapsError ? (
                  <p className="notice notice--error notice--inline">{mediaCapsError}</p>
                ) : null}

                {mediaCaps ? (
                  <>
                    <div className="engine-row">
                      <div>
                        <span className="field__label">Status</span>
                        {mediaCaps.available ? (
                          <span className="status-inline status-inline--ok">
                            <CheckCircle2 size={14} /> Ready
                          </span>
                        ) : (
                          <span className="status-inline status-inline--error">
                            <XCircle size={14} /> Unavailable
                          </span>
                        )}
                      </div>
                      <div>
                        <span className="field__label">FFmpeg</span>
                        <strong>{shortVersion(mediaCaps.ffmpegVersion)}</strong>
                      </div>
                      <div>
                        <span className="field__label">FFprobe</span>
                        <strong>{shortVersion(mediaCaps.ffprobeVersion)}</strong>
                      </div>
                      <div>
                        <span className="field__label">H.264 export</span>
                        <strong>{mediaCaps.h264Mf ? "Media Foundation" : "Unavailable"}</strong>
                      </div>
                    </div>

                    <p className="panel__text panel__text--fine">
                      Bundled LGPL build. Export uses Windows Media Foundation,
                      so no GPL x264 binary ships with the app.
                    </p>
                  </>
                ) : !mediaCapsError ? (
                  <p className="panel__text">Checking FFmpeg and FFprobe…</p>
                ) : null}
              </Card>

              <Card className="panel">
                <div className="panel__header">
                  <div className="panel__title">
                    <Cpu size={18} />
                    <h2>Hardware</h2>
                  </div>
                  <Button
                    variant="ghost"
                    size="sm"
                    icon={<RefreshCw size={14} />}
                    onClick={() => void loadCapabilities()}
                    loading={capabilitiesState === "loading"}
                    aria-label="Refresh hardware information"
                  />
                </div>

                {capabilitiesError ? (
                  <p className="notice notice--error notice--inline">{capabilitiesError}</p>
                ) : null}

                {capabilities ? (
                  <>
                    <dl className="detail-list">
                      <div>
                        <dt>CPU</dt>
                        <dd>{capabilities.cpuBrand}</dd>
                      </div>
                      <div>
                        <dt>Cores</dt>
                        <dd>
                          {capabilities.physicalCores} physical ·{" "}
                          {capabilities.logicalCores} logical
                        </dd>
                      </div>
                      <div>
                        <dt>Memory</dt>
                        <dd>
                          {formatBytes(capabilities.availableMemoryBytes)} available of{" "}
                          {formatBytes(capabilities.totalMemoryBytes)}
                        </dd>
                      </div>
                      <div>
                        <dt>GPU</dt>
                        <dd>
                          {capabilities.gpus.length === 0
                            ? "Not detected"
                            : capabilities.gpus
                                .map((gpu) => gpu.model ?? gpu.vendor ?? "Unknown adapter")
                                .join(", ")}
                        </dd>
                      </div>
                    </dl>
                    <div className="disk-list">
                      <span className="field__label">
                        <HardDrive size={13} /> Disks
                      </span>
                      {capabilities.disks.map((disk) => (
                        <div key={`${disk.mountPoint}-${disk.name}`} className="disk-row">
                          <span className="disk-row__name">
                            {disk.mountPoint} · {disk.name}
                          </span>
                          <span className="disk-row__free">
                            {formatBytes(disk.availableBytes)} free
                          </span>
                        </div>
                      ))}
                    </div>
                    <p className="panel__text panel__text--fine">
                      CPU-first processing. NVIDIA CUDA is optional and is only
                      offered when a compatible runtime and sufficient VRAM are
                      detected.
                    </p>
                  </>
                ) : (
                  <p className="panel__text">Reading hardware information…</p>
                )}
              </Card>
            </>
          ) : null}

          {section === "automation" ? (
            <>
              <Card className="panel">
                <div className="panel__header">
                  <div className="panel__title">
                    <Sparkles size={18} />
                    <h2>Local AI ranking</h2>
                  </div>
                </div>

                <label className="toggle-row">
                  <input
                    type="checkbox"
                    className="toggle-row__input"
                    checked={llmStatus?.rankingEnabled ?? false}
                    disabled={!llmStatus?.available}
                    onChange={(event) =>
                      void setLlmRankingEnabled(event.target.checked)
                    }
                  />
                  <span className="toggle-row__text">
                    <strong>Let the local LLM re-rank highlights</strong>
                    <span>
                      The heuristic scorer shortlists the candidates, then a
                      small local model ranks the top ones and writes their
                      titles and summaries. It never runs when its model is not
                      installed, and the heuristic reason stays visible.
                    </span>
                  </span>
                </label>

                {llmStatus ? (
                  <p className="panel__text panel__text--fine">
                    Model: {llmStatus.modelName} ·{" "}
                    {llmStatus.available ? "installed" : "not installed"}
                    {llmStatus.available && !llmStatus.rankingEnabled
                      ? " · ranking is off"
                      : ""}
                  </p>
                ) : null}

                {llmStatus && !llmStatus.available ? (
                  <p className="notice notice--error notice--inline">
                    {llmStatus.reason}
                  </p>
                ) : null}
              </Card>

              <Card className="panel">
                <div className="panel__header">
                  <div className="panel__title">
                    <Zap size={18} />
                    <h2>Automatic processing</h2>
                  </div>
                </div>

                <div className="automation-form">
                  <label className="toggle-row">
                    <input
                      type="checkbox"
                      className="toggle-row__input"
                      checked={automationForm.autoRunOnImport}
                      onChange={(event) =>
                        updateAutomation({ autoRunOnImport: event.target.checked })
                      }
                    />
                    <span className="toggle-row__text">
                      <strong>Run automatically when a video is imported</strong>
                      <span>
                        Turn off to start runs only from the Process button in a
                        project.
                      </span>
                    </span>
                  </label>

                  <label className="toggle-row">
                    <input
                      type="checkbox"
                      className="toggle-row__input"
                      checked={automationForm.autoExport}
                      onChange={(event) =>
                        updateAutomation({ autoExport: event.target.checked })
                      }
                    />
                    <span className="toggle-row__text">
                      <strong>Export the created clips automatically</strong>
                      <span>
                        Turn off to stop after captioned draft clips and review
                        them first.
                      </span>
                    </span>
                  </label>

                  <div className="field-row">
                    <label className="field">
                      <span className="field__label">Draft clips per video</span>
                      <input
                        className="input"
                        type="number"
                        min={1}
                        max={10}
                        value={automationForm.draftClips}
                        onChange={(event) =>
                          updateAutomation({ draftClips: Number(event.target.value) })
                        }
                      />
                    </label>
                    <label className="field">
                      <span className="field__label">Aspect ratio</span>
                      <select
                        className="input"
                        value={automationForm.aspectRatio}
                        onChange={(event) =>
                          updateAutomation({ aspectRatio: event.target.value })
                        }
                      >
                        {(clipOptions?.aspectRatios ?? ["9:16", "4:5", "1:1", "16:9"]).map(
                          (ratio) => (
                            <option key={ratio} value={ratio}>
                              {ratio}
                            </option>
                          ),
                        )}
                      </select>
                    </label>
                    <label className="field">
                      <span className="field__label">Crop</span>
                      <select
                        className="input"
                        value={automationForm.cropMode}
                        onChange={(event) =>
                          updateAutomation({ cropMode: event.target.value })
                        }
                      >
                        {(clipOptions?.cropModes ?? [
                          "blur",
                          "fit",
                          "center",
                          "top",
                          "bottom",
                          "left",
                          "right",
                          "smart",
                        ]).map((mode) => (
                          <option key={mode} value={mode}>
                            {mode}
                          </option>
                        ))}
                      </select>
                    </label>
                  </div>

                  <div className="field-row">
                    <label className="field">
                      <span className="field__label">Shortest clip (seconds)</span>
                      <input
                        className="input"
                        type="number"
                        min={1}
                        max={600}
                        value={Math.round(automationForm.minClipMs / 1000)}
                        onChange={(event) =>
                          updateAutomation({
                            minClipMs: Number(event.target.value) * 1000,
                          })
                        }
                      />
                    </label>
                    <label className="field">
                      <span className="field__label">Longest clip (seconds)</span>
                      <input
                        className="input"
                        type="number"
                        min={1}
                        max={600}
                        value={Math.round(automationForm.maxClipMs / 1000)}
                        onChange={(event) =>
                          updateAutomation({
                            maxClipMs: Number(event.target.value) * 1000,
                          })
                        }
                      />
                    </label>
                  </div>

                  <div>
                    <Button
                      variant="primary"
                      size="sm"
                      onClick={() => void saveAutomation()}
                    >
                      Save automation settings
                    </Button>
                  </div>
                </div>
              </Card>
            </>
          ) : null}

          {section === "storage" ? (
            <>
              <Card className="panel">
                <div className="panel__header">
                  <div className="panel__title">
                    <Database size={18} />
                    <h2>Storage</h2>
                  </div>
                </div>

                {appInfo ? (
                  <div className="storage-list">
                    <div>
                      <span className="field__label">Projects folder</span>
                      <CopyPath value={appInfo.projectsRoot} />
                      <Button
                        variant="ghost"
                        size="sm"
                        icon={<FolderOpen size={14} />}
                        onClick={() => void revealAppPath("projects")}
                      >
                        Open
                      </Button>
                    </div>
                    <div>
                      <span className="field__label">Application data</span>
                      <CopyPath value={appInfo.dataDir} />
                      <Button
                        variant="ghost"
                        size="sm"
                        icon={<FolderOpen size={14} />}
                        onClick={() => void revealAppPath("data")}
                      >
                        Open
                      </Button>
                    </div>
                    <div>
                      <span className="field__label">Project database</span>
                      <CopyPath value={appInfo.databasePath} />
                    </div>
                    <div>
                      <span className="field__label">Logs</span>
                      <CopyPath value={appInfo.logsDir} />
                      <Button
                        variant="ghost"
                        size="sm"
                        icon={<FolderOpen size={14} />}
                        onClick={() => void revealAppPath("logs")}
                      >
                        Open
                      </Button>
                    </div>
                  </div>
                ) : (
                  <p className="panel__text">Resolving storage locations…</p>
                )}

                <dl className="detail-list detail-list--tight">
                  <div>
                    <dt>Version</dt>
                    <dd>{appInfo?.version ?? "0.2.0"} (alpha)</dd>
                  </div>
                  <div>
                    <dt>Tauri</dt>
                    <dd>{appInfo?.tauriVersion ?? "—"}</dd>
                  </div>
                  <div>
                    <dt>IPC protocol</dt>
                    <dd>{appInfo?.protocolVersion ?? "clipforge.ipc/1"}</dd>
                  </div>
                </dl>
              </Card>

              <Card className="panel">
                <div className="panel__header">
                  <div className="panel__title">
                    <ShieldCheck size={18} />
                    <h2>Privacy</h2>
                  </div>
                </div>
                <ul className="check-list check-list--compact">
                  <li>
                    <CheckCircle2 size={15} className="check-list__ok" />
                    <div>
                      <strong>Local processing only</strong>
                      <span>
                        Media is never uploaded. There is no cloud analysis
                        path.
                      </span>
                    </div>
                  </li>
                  <li>
                    <CheckCircle2 size={15} className="check-list__ok" />
                    <div>
                      <strong>No telemetry or account</strong>
                      <span>
                        The app collects nothing and requires no sign-in.
                      </span>
                    </div>
                  </li>
                  <li>
                    <CheckCircle2 size={15} className="check-list__ok" />
                    <div>
                      <strong>Originals untouched</strong>
                      <span>
                        Source files are opened read-only; exports are new
                        files.
                      </span>
                    </div>
                  </li>
                </ul>
                <p className="panel__text panel__text--fine">
                  Network access is only used for explicit model downloads and
                  optional update checks. Logs stay in the app data folder.
                </p>
              </Card>

              <Card className="panel">
                <div className="panel__header">
                  <div className="panel__title">
                    <RefreshCw size={18} />
                    <h2>Updates</h2>
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    icon={<RefreshCw size={14} />}
                    loading={checkingUpdate}
                    onClick={() => void checkUpdates()}
                  >
                    Check for updates
                  </Button>
                </div>

                {updateError ? (
                  <p className="notice notice--error notice--inline">
                    {updateError}
                  </p>
                ) : null}

                {updateInfo ? (
                  updateInfo.updateAvailable ? (
                    <div className="update-result">
                      <p className="panel__text">
                        <strong>Version {updateInfo.latest} is available</strong>{" "}
                        (you have {updateInfo.current}).
                      </p>
                      {updateInfo.notes ? (
                        <pre className="update-notes">{updateInfo.notes}</pre>
                      ) : null}
                      <Button
                        size="sm"
                        variant="primary"
                        onClick={() => void api.openReleaseUrl(updateInfo.url)}
                      >
                        Open the release page
                      </Button>
                    </div>
                  ) : (
                    <p className="panel__text">
                      You are on the latest version ({updateInfo.current}).
                    </p>
                  )
                ) : (
                  <p className="panel__text">
                    Checks the public releases on GitHub when you ask. Nothing
                    about you or this installation is sent.
                  </p>
                )}
              </Card>
            </>
          ) : null}
        </div>
      </div>
    </div>
  );
}
