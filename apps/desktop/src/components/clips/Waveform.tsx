import { useRef, type PointerEvent as ReactPointerEvent } from "react";

interface WaveformProps {
  peaks: number[];
  durationMs: number;
  segments: Array<{ startMs: number; endMs: number }>;
  onChange: (index: number, startMs: number, endMs: number) => void;
  /** Called once when a drag begins, so the whole drag is one undo step. */
  onDragStart?: () => void;
}

const HEIGHT = 120;
const MIN_SEGMENT_MS = 200;

/**
 * Audio waveform of the source file with the clip's segments overlaid.
 * Dragging a segment edge trims it - the same edit as typing the seconds,
 * just direct.
 */
export function Waveform({
  peaks,
  durationMs,
  segments,
  onChange,
  onDragStart,
}: WaveformProps) {
  const svgRef = useRef<SVGSVGElement>(null);

  if (durationMs <= 0 || peaks.length === 0) return null;

  const width = peaks.length;
  const msToX = (ms: number) =>
    (Math.min(Math.max(ms, 0), durationMs) / durationMs) * width;

  const drag = (
    index: number,
    edge: "start" | "end",
    event: ReactPointerEvent<SVGRectElement>,
  ) => {
    event.preventDefault();
    const svg = svgRef.current;
    const segment = segments[index];
    if (!svg || !segment) return;
    const rect = svg.getBoundingClientRect();
    event.currentTarget.setPointerCapture(event.pointerId);
    onDragStart?.();

    const move = (moveEvent: PointerEvent) => {
      const ratio = Math.min(
        1,
        Math.max(0, (moveEvent.clientX - rect.left) / rect.width),
      );
      const ms = Math.round(ratio * durationMs);
      if (edge === "start") {
        onChange(index, Math.min(ms, segment.endMs - MIN_SEGMENT_MS), segment.endMs);
      } else {
        onChange(index, segment.startMs, Math.max(ms, segment.startMs + MIN_SEGMENT_MS));
      }
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  return (
    <div className="waveform">
      <svg
        ref={svgRef}
        viewBox={`0 0 ${width} ${HEIGHT}`}
        preserveAspectRatio="none"
        className="waveform__svg"
        role="img"
        aria-label="Audio waveform with the clip's segments highlighted"
      >
        {peaks.map((peak, index) => {
          const height = Math.max(1, peak * HEIGHT);
          return (
            <rect
              key={index}
              x={index}
              y={(HEIGHT - height) / 2}
              width={0.8}
              height={height}
              className="waveform__bar"
            />
          );
        })}
        {segments.map((segment, index) => {
          if (
            !Number.isFinite(segment.startMs) ||
            !Number.isFinite(segment.endMs) ||
            segment.endMs <= segment.startMs
          ) {
            return null;
          }
          const x = msToX(segment.startMs);
          const segmentWidth = Math.max(2, msToX(segment.endMs) - x);
          return (
            <g key={index}>
              <rect
                x={x}
                y={0}
                width={segmentWidth}
                height={HEIGHT}
                className="waveform__segment"
              />
              <rect
                x={Math.max(0, x - 3)}
                y={0}
                width={6}
                height={HEIGHT}
                className="waveform__handle"
                onPointerDown={(event) => drag(index, "start", event)}
              />
              <rect
                x={Math.min(width - 6, x + segmentWidth - 3)}
                y={0}
                width={6}
                height={HEIGHT}
                className="waveform__handle"
                onPointerDown={(event) => drag(index, "end", event)}
              />
            </g>
          );
        })}
      </svg>
      <p className="waveform__hint">
        Drag the edges of a highlighted range to trim it.
      </p>
    </div>
  );
}
