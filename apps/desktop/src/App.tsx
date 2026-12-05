import { useEffect } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { Sidebar } from "./components/layout/Sidebar";
import { ToastHost } from "./components/common/ToastHost";
import { CreateProjectModal } from "./components/dashboard/CreateProjectModal";
import { Dashboard } from "./app/Dashboard";
import { Projects } from "./app/Projects";
import { ProjectDetail } from "./app/ProjectDetail";
import { Settings } from "./app/Settings";
import { useAppStore } from "./stores/appStore";
import type { BackendStatus } from "./types";

export default function App() {
  const view = useAppStore((state) => state.view);
  const initialize = useAppStore((state) => state.initialize);
  const setBackendStatus = useAppStore((state) => state.setBackendStatus);
  const openCreateModal = useAppStore((state) => state.openCreateModal);

  useEffect(() => {
    void initialize();
  }, [initialize]);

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

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "n") {
        event.preventDefault();
        openCreateModal();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [openCreateModal]);

  return (
    <div className="app-shell">
      <Sidebar />
      <main className="app-main">
        {view === "dashboard" ? <Dashboard /> : null}
        {view === "projects" ? <Projects /> : null}
        {view === "project" ? <ProjectDetail /> : null}
        {view === "settings" ? <Settings /> : null}
      </main>
      <CreateProjectModal />
      <ToastHost />
    </div>
  );
}
