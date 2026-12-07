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

// The default WebView2 menu (Back, Refresh, Save as, Print, ...) is not part of
// this app. Keep it only where the user can actually edit text, so paste and
// spell-check still work in fields.
document.addEventListener("contextmenu", (event) => {
  const target = event.target;
  const editable =
    target instanceof Element &&
    target.closest("input, textarea, [contenteditable='true']");
  if (!editable) event.preventDefault();
});

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
