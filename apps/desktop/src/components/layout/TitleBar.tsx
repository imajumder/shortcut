import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Minus, Square, X } from "lucide-react";

/**
 * Custom window chrome for the borderless main window.
 *
 * It is a normal layout row (not an overlay), so the controls can never sit on
 * top of app content. The empty area is a Tauri drag region; double-clicking it
 * toggles maximize like a native title bar.
 */
export function TitleBar() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const window = getCurrentWindow();
    let disposed = false;
    let unlisten: (() => void) | undefined;

    void window.isMaximized().then((value) => {
      if (!disposed) setMaximized(value);
    });
    void window.onResized(() => {
      void window.isMaximized().then((value) => {
        if (!disposed) setMaximized(value);
      });
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const window = getCurrentWindow();

  return (
    <header className="title-bar">
      <div
        className="title-bar__drag"
        data-tauri-drag-region
        onDoubleClick={() => void window.toggleMaximize()}
      />
      <div className="title-bar__controls">
        <button
          type="button"
          className="title-bar__button"
          aria-label="Minimize"
          title="Minimize"
          onClick={() => void window.minimize()}
        >
          <Minus size={15} />
        </button>
        <button
          type="button"
          className="title-bar__button"
          aria-label={maximized ? "Restore" : "Maximize"}
          title={maximized ? "Restore" : "Maximize"}
          onClick={() => void window.toggleMaximize()}
        >
          <Square size={maximized ? 12 : 13} />
        </button>
        <button
          type="button"
          className="title-bar__button title-bar__button--close"
          aria-label="Close"
          title="Close"
          onClick={() => void window.close()}
        >
          <X size={16} />
        </button>
      </div>
    </header>
  );
}
