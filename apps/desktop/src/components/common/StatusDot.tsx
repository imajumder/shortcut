import type { BackendState } from "../../types";

const LABELS: Record<BackendState, string> = {
  starting: "Starting",
  online: "Engine online",
  offline: "Engine offline",
  crashed: "Engine crashed",
};

interface StatusDotProps {
  state: BackendState;
  showLabel?: boolean;
}

export function StatusDot({ state, showLabel = true }: StatusDotProps) {
  return (
    <span className={`status status--${state}`} title={LABELS[state]}>
      <span className="status__dot" aria-hidden="true" />
      {showLabel ? <span>{LABELS[state]}</span> : null}
    </span>
  );
}
