import {
  FolderKanban,
  LayoutDashboard,
  Settings2,
  Workflow,
  type LucideIcon,
} from "lucide-react";
import { useAppStore } from "../../stores/appStore";
import { api } from "../../services/api";
import type { View } from "../../types";

const NAV_ITEMS: Array<{ view: View; label: string; icon: LucideIcon }> = [
  { view: "dashboard", label: "Home", icon: LayoutDashboard },
  { view: "projects", label: "Projects", icon: FolderKanban },
  { view: "automate", label: "Automate", icon: Workflow },
  { view: "settings", label: "Settings", icon: Settings2 },
];

export function Sidebar() {
  const view = useAppStore((state) => state.view);
  const setView = useAppStore((state) => state.setView);
  const appInfo = useAppStore((state) => state.appInfo);

  return (
    <aside className="sidebar">
      <button
        className="brand"
        onClick={() => void api.openProjectRepository()}
        aria-label="Open the Shortcut repository on GitHub"
        title="github.com/imajumder/shortcut"
        type="button"
      >
        <img src="/clipforge-mark.svg" alt="" className="brand__mark" />
        <span className="brand__name">Shortcut</span>
      </button>

      <nav className="nav" aria-label="Main navigation">
        {NAV_ITEMS.map((item) => {
          const Icon = item.icon;
          const active =
            view === item.view || (item.view === "projects" && view === "project");
          return (
            <button
              key={item.view}
              type="button"
              className={`nav__item ${active ? "nav__item--active" : ""}`}
              onClick={() => setView(item.view)}
              aria-current={active ? "page" : undefined}
              aria-label={item.label}
              title={item.label}
            >
              <Icon size={18} aria-hidden="true" />
              <span>{item.label}</span>
            </button>
          );
        })}
      </nav>

      <div className="sidebar__spacer" />

      <div className="sidebar__footer">
        <p className="sidebar__privacy">Your media stays on this computer.</p>
        <span className="sidebar__version">Version {appInfo?.version ?? "0.2.0"}</span>
      </div>
    </aside>
  );
}
