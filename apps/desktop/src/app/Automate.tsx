import { useCallback, useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  FolderOpen,
  Plus,
  RefreshCw,
  ScanLine,
  Share2,
  Trash2,
  Video,
  Workflow,
  XCircle,
} from "lucide-react";
import { api, toApiError } from "../services/api";
import { useAppStore } from "../stores/appStore";
import type {
  AutomationCenterSettings,
  AutomationSchedule,
  WatchedFileRecord,
  YouTubeStatus,
} from "../types";
import { formatDate } from "../utils/format";
import { Button } from "../components/common/Button";
import { Card } from "../components/common/Card";

const MODES: Array<{ id: AutomationCenterSettings["mode"]; label: string; hint: string }> = [
  {
    id: "immediate",
    label: "As soon as a video appears",
    hint: "Every new file in the watch folder is processed right away.",
  },
  {
    id: "scheduled",
    label: "Only at scheduled times",
    hint: "Files wait in the folder and are processed at the times below.",
  },
];

const OUTPUTS: Array<{
  id: AutomationCenterSettings["outputKind"];
  label: string;
  hint: string;
  disabled?: boolean;
}> = [
  {
    id: "local",
    label: "Save clips locally",
    hint: "Finished clips are copied into the folder you choose.",
  },
  {
    id: "youtube",
    label: "Upload to YouTube",
    hint: "Finished clips are uploaded to the channel connected below.",
  },
  {
    id: "instagram",
    label: "Instagram",
    hint: "Coming later: the Instagram API is not wired yet.",
    disabled: true,
  },
];

function newSchedule(): AutomationSchedule {
  return {
    // The id only has to be unique inside this settings list.
    id: `s-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
    time: "03:00",
    maxVideos: 3,
  };
}

const STATUS_ICON: Record<WatchedFileRecord["status"], typeof Clock> = {
  pending: Clock,
  processing: RefreshCw,
  completed: CheckCircle2,
  failed: XCircle,
  skipped: AlertTriangle,
};

export function Automate() {
  const pushToast = useAppStore((state) => state.pushToast);

  const [settings, setSettings] = useState<AutomationCenterSettings | null>(null);
  const [activity, setActivity] = useState<WatchedFileRecord[]>([]);
  const [youtube, setYouTube] = useState<YouTubeStatus | null>(null);
  const [saving, setSaving] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [channel, setChannel] = useState<string | null>(null);
  const [verifying, setVerifying] = useState(false);

  const [clientId, setClientId] = useState("");
  const [clientSecret, setClientSecret] = useState("");
  const [refreshToken, setRefreshToken] = useState("");
  const [savingCredentials, setSavingCredentials] = useState(false);

  const loadActivity = useCallback(async () => {
    try {
      setActivity(await api.listWatchedFiles(30));
    } catch {
      // The activity list is informational; the page still works without it.
    }
  }, []);

  useEffect(() => {
    let active = true;
    Promise.all([
      api.getAutomationCenterSettings(),
      api.getYouTubeStatus(),
      api.listWatchedFiles(30),
    ]).then(
      ([nextSettings, nextYouTube, nextActivity]) => {
        if (!active) return;
        setSettings(nextSettings);
        setYouTube(nextYouTube);
        setClientId(nextYouTube.clientId);
        setActivity(nextActivity);
        setError(null);
      },
      (loadError: unknown) => {
        if (!active) return;
        setError(toApiError(loadError).message);
      },
    );
    return () => {
      active = false;
    };
  }, []);

  const apply = async (patch: Partial<AutomationCenterSettings>) => {
    if (!settings) return;
    const next = { ...settings, ...patch };
    setSettings(next);
    setSaving(true);
    try {
      const saved = await api.setAutomationCenterSettings(next);
      setSettings(saved);
      setError(null);
    } catch (saveError) {
      setError(toApiError(saveError).message);
      // Roll back to what the backend actually holds.
      try {
        setSettings(await api.getAutomationCenterSettings());
      } catch {
        // Keep the optimistic value; the error message explains the failure.
      }
    } finally {
      setSaving(false);
    }
  };

  const chooseFolder = async (kind: "watch" | "output") => {
    try {
      const selection = await open({ directory: true, multiple: false });
      if (typeof selection !== "string") return;
      await apply(
        kind === "watch"
          ? { watchFolder: selection }
          : { localOutputFolder: selection },
      );
    } catch (pickerError) {
      pushToast({
        kind: "error",
        title: "Could not open the folder picker",
        detail: pickerError instanceof Error ? pickerError.message : String(pickerError),
      });
    }
  };

  const scanNow = async () => {
    setScanning(true);
    try {
      const pending = await api.scanWatchFolderNow();
      await loadActivity();
      pushToast({
        kind: "info",
        title: "Watch folder scanned",
        detail:
          pending === 0
            ? "No new videos are waiting."
            : `${pending} video${pending === 1 ? "" : "s"} waiting to be processed.`,
      });
    } catch (scanError) {
      pushToast({
        kind: "error",
        title: "Could not scan the folder",
        detail: toApiError(scanError).message,
      });
    } finally {
      setScanning(false);
    }
  };

  const updateSchedule = (id: string, patch: Partial<AutomationSchedule>) => {
    if (!settings) return;
    void apply({
      schedules: settings.schedules.map((entry) =>
        entry.id === id ? { ...entry, ...patch } : entry,
      ),
    });
  };

  const removeSchedule = (id: string) => {
    if (!settings) return;
    void apply({
      schedules: settings.schedules.filter((entry) => entry.id !== id),
    });
  };

  const saveCredentials = async () => {
    setSavingCredentials(true);
    try {
      const status = await api.saveYouTubeCredentials(
        clientId,
        clientSecret,
        refreshToken,
      );
      setYouTube(status);
      setClientSecret("");
      setRefreshToken("");
      setChannel(null);
      pushToast({
        kind: "success",
        title: "YouTube credentials saved",
        detail: "Use Verify connection to check them against Google.",
      });
    } catch (credentialsError) {
      pushToast({
        kind: "error",
        title: "Could not save the credentials",
        detail: toApiError(credentialsError).message,
      });
    } finally {
      setSavingCredentials(false);
    }
  };

  const verify = async () => {
    setVerifying(true);
    try {
      const name = await api.verifyYouTube();
      setChannel(name);
      pushToast({
        kind: "success",
        title: "YouTube connected",
        detail: `Channel: ${name}`,
      });
    } catch (verifyError) {
      setChannel(null);
      pushToast({
        kind: "error",
        title: "YouTube check failed",
        detail: toApiError(verifyError).message,
      });
    } finally {
      setVerifying(false);
    }
  };

  const clearCredentials = async () => {
    try {
      setYouTube(await api.clearYouTubeCredentials());
      setClientId("");
      setClientSecret("");
      setRefreshToken("");
      setChannel(null);
    } catch (clearError) {
      pushToast({
        kind: "error",
        title: "Could not clear the credentials",
        detail: toApiError(clearError).message,
      });
    }
  };

  const schedules = useMemo(
    () => [...(settings?.schedules ?? [])].sort((a, b) => a.time.localeCompare(b.time)),
    [settings],
  );

  const enabled = settings?.backgroundEnabled ?? false;
  const lockedTitle = enabled
    ? undefined
    : "Turn on Run in background to use these settings.";

  return (
    <div className="screen">
      <header className="screen__header">
        <div>
          <p className="eyebrow">Automation</p>
          <h1>Automate</h1>
          <p className="screen__subtitle">
            Watch a folder, process new videos and deliver the clips while
            Shortcut runs in the background.
          </p>
        </div>
      </header>

      {error ? <p className="notice notice--error notice--inline">{error}</p> : null}

      <Card className="panel automate-master">
        <label className="toggle-row toggle-row--strong">
          <input
            type="checkbox"
            className="toggle-row__input"
            checked={enabled}
            disabled={!settings || saving}
            onChange={(event) =>
              void apply({ backgroundEnabled: event.target.checked })
            }
          />
          <span className="toggle-row__text">
            <strong>Run in background</strong>
            <span>
              Keeps Shortcut in the notification area after the window is
              closed. Scheduled runs and folder watching only happen while this
              is on.
            </span>
          </span>
        </label>
      </Card>

      <fieldset className="automate-body" disabled={!enabled} title={lockedTitle}>
        <Card className="panel">
          <div className="panel__header">
            <div className="panel__title">
              <FolderOpen size={18} />
              <h2>Watch folder</h2>
            </div>
            <div className="panel__actions">
              <Button
                variant="ghost"
                size="sm"
                icon={<ScanLine size={14} />}
                loading={scanning}
                disabled={!settings?.watchFolder}
                onClick={() => void scanNow()}
              >
                Scan now
              </Button>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void chooseFolder("watch")}
              >
                Choose folder
              </Button>
            </div>
          </div>

          {settings?.watchFolder ? (
            <code className="path-block">{settings.watchFolder}</code>
          ) : (
            <p className="panel__text">
              No folder selected yet. Drop recordings into one folder and
              Shortcut picks them up.
            </p>
          )}

          <p className="panel__text panel__text--fine">
            A file is only picked up once it has stopped changing, so a video
            that is still copying is never processed half-written.
          </p>
        </Card>

        <Card className="panel">
          <div className="panel__header">
            <div className="panel__title">
              <Clock size={18} />
              <h2>When to process</h2>
            </div>
          </div>

          <div className="choice-list">
            {MODES.map((mode) => (
              <label key={mode.id} className="choice-row">
                <input
                  type="radio"
                  name="automation-mode"
                  checked={settings?.mode === mode.id}
                  onChange={() => void apply({ mode: mode.id })}
                />
                <span>
                  <strong>{mode.label}</strong>
                  <span>{mode.hint}</span>
                </span>
              </label>
            ))}
          </div>

          {settings?.mode === "scheduled" ? (
            <div className="schedule-list">
              {schedules.length === 0 ? (
                <p className="panel__text">
                  No times yet. Add at least one, for example 03:00.
                </p>
              ) : null}
              {schedules.map((schedule) => (
                <div className="schedule-row" key={schedule.id}>
                  <input
                    className="input"
                    type="time"
                    value={schedule.time}
                    onChange={(event) =>
                      updateSchedule(schedule.id, { time: event.target.value })
                    }
                    aria-label="Scheduled time"
                  />
                  <label className="schedule-row__count">
                    <span>Videos</span>
                    <input
                      className="input"
                      type="number"
                      min={1}
                      max={50}
                      value={schedule.maxVideos}
                      onChange={(event) =>
                        updateSchedule(schedule.id, {
                          maxVideos: Number(event.target.value),
                        })
                      }
                    />
                  </label>
                  <Button
                    variant="ghost"
                    size="sm"
                    icon={<Trash2 size={14} />}
                    aria-label="Remove this time"
                    onClick={() => removeSchedule(schedule.id)}
                  />
                </div>
              ))}
              <Button
                variant="secondary"
                size="sm"
                icon={<Plus size={14} />}
                disabled={(settings?.schedules.length ?? 0) >= 24}
                onClick={() =>
                  void apply({
                    schedules: [...(settings?.schedules ?? []), newSchedule()],
                  })
                }
              >
                Add a time
              </Button>
            </div>
          ) : null}
        </Card>

        <Card className="panel">
          <div className="panel__header">
            <div className="panel__title">
              <Workflow size={18} />
              <h2>What to do with the clips</h2>
            </div>
          </div>

          <div className="choice-list">
            {OUTPUTS.map((output) => (
              <label
                key={output.id}
                className={`choice-row ${output.disabled ? "choice-row--disabled" : ""}`.trim()}
              >
                <input
                  type="radio"
                  name="automation-output"
                  checked={settings?.outputKind === output.id}
                  disabled={output.disabled}
                  onChange={() => void apply({ outputKind: output.id })}
                />
                <span>
                  <strong>{output.label}</strong>
                  <span>{output.hint}</span>
                </span>
              </label>
            ))}
          </div>

          {settings?.outputKind === "local" ? (
            <div className="field-row">
              <div className="field field--grow">
                <span className="field__label">Output folder</span>
                <code className="path-block">
                  {settings.localOutputFolder ?? "No folder selected"}
                </code>
              </div>
              <Button
                variant="secondary"
                size="sm"
                icon={<FolderOpen size={14} />}
                onClick={() => void chooseFolder("output")}
              >
                Choose
              </Button>
            </div>
          ) : null}

          {settings?.outputKind === "youtube" ? (
            <label className="field">
              <span className="field__label">YouTube privacy</span>
              <select
                className="input"
                value={settings.youtubePrivacy}
                onChange={(event) =>
                  void apply({
                    youtubePrivacy: event.target
                      .value as AutomationCenterSettings["youtubePrivacy"],
                  })
                }
              >
                <option value="private">Private</option>
                <option value="unlisted">Unlisted</option>
                <option value="public">Public</option>
              </select>
            </label>
          ) : null}
        </Card>

        <Card className="panel">
          <div className="panel__header">
            <div className="panel__title">
              <RefreshCw size={18} />
              <h2>Activity</h2>
            </div>
            <Button
              variant="ghost"
              size="sm"
              icon={<RefreshCw size={14} />}
              onClick={() => void loadActivity()}
            >
              Refresh
            </Button>
          </div>

          {activity.length === 0 ? (
            <p className="panel__text">
              Nothing has been picked up yet. Videos appear here once they are
              found in the watch folder.
            </p>
          ) : (
            <ul className="activity-list">
              {activity.map((entry) => {
                const Icon = STATUS_ICON[entry.status];
                return (
                  <li key={entry.id} className={`activity-row activity-row--${entry.status}`}>
                    <Icon size={15} className="activity-row__icon" />
                    <div className="activity-row__main">
                      <strong title={entry.path}>
                        {entry.path.split(/[\\/]/).pop()}
                      </strong>
                      <span>
                        {entry.status}
                        {entry.clipsSaved > 0 ? ` · ${entry.clipsSaved} clips delivered` : ""}
                        {" · "}
                        {formatDate(entry.discoveredAt)}
                      </span>
                      {entry.errorMessage ? (
                        <span className="activity-row__error">{entry.errorMessage}</span>
                      ) : null}
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </Card>

        <Card className="panel">
          <div className="panel__header">
            <div className="panel__title">
              <Share2 size={18} />
              <h2>Socials</h2>
            </div>
            {youtube?.configured ? (
              <span className="job-badge job-badge--completed">
                <CheckCircle2 size={11} /> YouTube configured
              </span>
            ) : null}
          </div>

          <div className="social-card">
            <div className="social-card__head">
              <Video size={18} />
              <div>
                <strong>YouTube</strong>
                <span>
                  Uploads use your own Google Cloud OAuth client. The refresh
                  token is stored locally on this PC.
                </span>
              </div>
            </div>

            <div className="form">
              <label className="field">
                <span className="field__label">OAuth client ID</span>
                <input
                  className="input"
                  value={clientId}
                  placeholder="xxxxx.apps.googleusercontent.com"
                  onChange={(event) => setClientId(event.target.value)}
                />
              </label>
              <label className="field">
                <span className="field__label">
                  Client secret {youtube?.hasSecret ? "· saved" : ""}
                </span>
                <input
                  className="input"
                  type="password"
                  value={clientSecret}
                  placeholder={youtube?.hasSecret ? "Saved - leave empty to keep" : ""}
                  onChange={(event) => setClientSecret(event.target.value)}
                />
              </label>
              <label className="field">
                <span className="field__label">
                  Refresh token {youtube?.hasRefreshToken ? "· saved" : ""}
                </span>
                <input
                  className="input"
                  type="password"
                  value={refreshToken}
                  placeholder={youtube?.hasRefreshToken ? "Saved - leave empty to keep" : ""}
                  onChange={(event) => setRefreshToken(event.target.value)}
                />
              </label>
            </div>

            {channel ? (
              <p className="panel__text">
                Connected channel: <strong>{channel}</strong>
              </p>
            ) : null}

            <div className="social-card__actions">
              <Button
                variant="primary"
                size="sm"
                loading={savingCredentials}
                onClick={() => void saveCredentials()}
              >
                Save credentials
              </Button>
              <Button
                variant="secondary"
                size="sm"
                loading={verifying}
                disabled={!youtube?.configured}
                onClick={() => void verify()}
              >
                Verify connection
              </Button>
              {youtube?.configured ? (
                <Button
                  variant="ghost"
                  size="sm"
                  icon={<Trash2 size={14} />}
                  onClick={() => void clearCredentials()}
                >
                  Disconnect
                </Button>
              ) : null}
            </div>
          </div>

          <div className="social-card social-card--muted">
            <div className="social-card__head">
              <Share2 size={18} />
              <div>
                <strong>Instagram</strong>
                <span>
                  Not available yet. Instagram publishing needs a public video
                  URL, so it will arrive in a later release.
                </span>
              </div>
            </div>
          </div>
        </Card>
      </fieldset>
    </div>
  );
}
