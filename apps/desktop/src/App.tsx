import { useEffect, useRef, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { Sidebar } from "./components/layout/Sidebar";
import { TitleBar } from "./components/layout/TitleBar";
import { BootSplash } from "./components/common/BootSplash";
import { ErrorBoundary } from "./components/common/ErrorBoundary";
import { ToastHost } from "./components/common/ToastHost";
import { CreateProjectModal } from "./components/dashboard/CreateProjectModal";
import { Dashboard } from "./app/Dashboard";
import { Projects } from "./app/Projects";
import { ProjectDetail } from "./app/ProjectDetail";
import { Settings } from "./app/Settings";
import { Automate } from "./app/Automate";
import { useAppStore } from "./stores/appStore";
import type { BackendStatus, View } from "./types";

export default function App() {
  const view = useAppStore((state) => state.view);
  const booted = useAppStore((state) => state.booted);
  const setBackendStatus = useAppStore((state) => state.setBackendStatus);
  const openCreateModal = useAppStore((state) => state.openCreateModal);
  const setView = useAppStore((state) => state.setView);
  const backend = useAppStore((state) => state.backend);
  const appInfo = useAppStore((state) => state.appInfo);
  const projects = useAppStore((state) => state.projects);
  const mainRef = useRef<HTMLElement>(null);

  // Keep the splash mounted for one short crossfade once the boot sequence
  // finishes, instead of swapping it out in a single frame.
  const [splashGone, setSplashGone] = useState(false);
  useEffect(() => {
    if (!booted) return;
    const timer = window.setTimeout(() => setSplashGone(true), 420);
    return () => window.clearTimeout(timer);
  }, [booted]);

  // A new screen always starts at the top. Without this, switching views while
  // scrolled down leaves the scroll position past the (shorter) new content,
  // which the browser then clamps, making the page jump upwards.
  useEffect(() => {
    mainRef.current?.scrollTo({ top: 0 });
  }, [view]);

  useEffect(() => {
    let unlisten: UnlistenFn | undefined;
    let disposed = false;

    void listen<BackendStatus>("backend://status", (event) => {
      setBackendStatus(event.payload);
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [setBackendStatus]);

  // Global shortcuts. Editor-local ones (undo/redo/save) live in the editor.
  useEffect(() => {
    const shortcuts: View[] = ["dashboard", "projects", "automate", "settings"];
    const handleKeyDown = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
      const key = event.key.toLowerCase();
      if (key === "n" && !event.shiftKey) {
        event.preventDefault();
        openCreateModal();
        return;
      }
      const index = Number(event.key) - 1;
      const target = shortcuts[index];
      if (Number.isInteger(index) && target) {
        event.preventDefault();
        setView(target);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [openCreateModal, setView]);

  return (
    <>
      {!splashGone ? <BootSplash leaving={booted} /> : null}
      {booted ? (
        <div className="app-shell app-shell--ready">
          <TitleBar />
          <Sidebar />
          <main className="app-main" ref={mainRef}>
            <ErrorBoundary scope="this screen" key={view}>
              {view === "dashboard" ? <Dashboard /> : null}
              {view === "projects" ? <Projects /> : null}
              {view === "project" ? <ProjectDetail /> : null}
              {view === "settings" ? <Settings /> : null}
              {view === "automate" ? <Automate /> : null}
            </ErrorBoundary>
          </main>
          <footer className="status-bar" aria-label="Application status">
            <span
              className={`status-bar__dot status-bar__dot--${backend?.state ?? "offline"}`}
              aria-hidden="true"
            />
            <span>
              {backend?.state === "online"
                ? "Engine online"
                : backend?.state ?? "Starting"}
            </span>
            <span className="status-bar__sep">·</span>
            <span className="status-bar__path" title={appInfo?.dataDir}>
              {appInfo?.dataDir ?? "Local data"}
            </span>
            <span className="status-bar__spacer" />
            <span>
              {projects.length} project{projects.length === 1 ? "" : "s"}
            </span>
            <span className="status-bar__sep">·</span>
            <span>Shortcut v{appInfo?.version ?? "0.2.0"}</span>
          </footer>
          <CreateProjectModal />
          <ToastHost />
        </div>
      ) : null}
    </>
  );
}
