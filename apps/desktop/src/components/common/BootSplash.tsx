export function BootSplash({ leaving = false }: { leaving?: boolean }) {
  return (
    <div
      className={`boot-splash ${leaving ? "boot-splash--leaving" : ""}`.trim()}
      role="status"
      aria-live="polite"
      aria-hidden={leaving}
    >
      <div className="boot-splash__inner">
        <div className="boot-splash__logo" aria-hidden="true">S</div>
        <p className="boot-splash__title">Shortcut</p>
        <p className="boot-splash__hint">Starting…</p>
      </div>
    </div>
  );
}
