import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { useAppStore } from "./stores/appStore";
import "./styles/global.css";

const container = document.getElementById("root");
if (!container) {
  throw new Error("Root element not found");
}

// Start the launch sequence (app info, projects, capabilities and the
// system check) before the first render, so the system check is done
// before the UI is even visible.
void useAppStore.getState().initialize();

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
