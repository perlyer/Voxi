import { useId, type CSSProperties } from "react";

export type BrandMarkMood = "idle" | "recording" | "processing";
export type BrandMarkVariant = "compact" | "wide";

export interface BrandMarkProps {
  className?: string;
  /** Accessible name when used alone. Omit when the wordmark text is present. */
  title?: string;
  /** Live visual state driving the acoustic dot-wave cadence. */
  mood?: BrandMarkMood;
  /** Wide shows the Minimal Mono dot field on both sides; compact keeps sidebar clarity. */
  variant?: BrandMarkVariant;
  /** Render the radiating dot field inside this SVG (false when paired with AcousticWaveField). */
  showDots?: boolean;
  /** Disable SVG motion when needed (reduced-motion CSS still applies). */
  animated?: boolean;
}

const LATTICE_PATH =
  "M12 45 L52 5 M12 33 L40 5 M24 45 L52 17 M12 21 L28 5 M36 45 L52 29 " +
  "M12 5 L52 45 M24 5 L52 33 M12 17 L40 45 M36 5 L52 21 M12 29 L28 45 " +
  "M20 25 H44";

const CRADLE_PATH =
  "M13.5 29 V33 C13.5 43.2 21.8 51.5 32 51.5 C42.2 51.5 50.5 43.2 50.5 33 V29";

interface DotNode {
  x: number;
  y: number;
  delaySec: number;
  peak: number;
  radius: number;
  color: string;
  ring: boolean;
}

const WIDE_DOTS: readonly DotNode[] = (() => {
  const nodes: DotNode[] = [];
  const cx = 180;
  const cy = 71;

  for (let x = 15; x <= 345; x += 15) {
    for (let y = 11; y <= 146; y += 15) {
      // Elliptical clearance around the microphone capsule, cradle, and stem
      if (Math.hypot((x - cx) / 30, (y - 76) / 38) < 1.0) continue;

      const normDist = Math.hypot((x - cx) / 172, (y - cy) / 70);
      if (normDist > 1.0) continue;

      const falloff = Math.pow(Math.max(0, 1 - normDist), 1.2);
      const peak = Number((0.14 + 0.54 * falloff).toFixed(3));
      const color =
        normDist < 0.45
          ? "rgba(255, 107, 0, 0.94)"
          : normDist < 0.72
            ? "rgba(255, 168, 102, 0.78)"
            : "rgba(247, 247, 248, 0.58)";

      nodes.push({
        x,
        y,
        delaySec: Number((normDist * 1.25).toFixed(2)),
        peak,
        radius: normDist < 0.45 ? 1.45 : normDist < 0.72 ? 1.18 : 0.95,
        color,
        ring: normDist < 0.48,
      });
    }
  }
  return nodes;
})();

const ONBOARD_WAVE_DOTS: readonly DotNode[] = (() => {
  const nodes: DotNode[] = [];

  for (let x = -342; x <= 342; x += 18) {
    for (let y = -342; y <= 342; y += 18) {
      if (Math.hypot(x / 34, y / 40) < 1.0) continue;

      const dist = Math.hypot(x, y);
      const normDist = Math.min(1, dist / 340);
      const peak = Number((0.13 + 0.52 * Math.pow(1 - normDist, 1.2)).toFixed(3));
      const color =
        normDist < 0.38
          ? "rgba(255, 107, 0, 0.94)"
          : normDist < 0.7
            ? "rgba(255, 168, 102, 0.78)"
            : "rgba(247, 247, 248, 0.58)";

      nodes.push({
        x,
        y,
        delaySec: Number((normDist * 1.55).toFixed(2)),
        peak,
        radius: normDist < 0.34 ? 1.45 : normDist < 0.66 ? 1.18 : 0.95,
        color,
        ring: normDist < 0.42,
      });
    }
  }
  return nodes;
})();

function renderDotNodes(dots: readonly DotNode[], ringRadius: number) {
  return dots.map((dot) => {
    const style = {
      "--dot-delay": `${dot.delaySec}s`,
      "--dot-peak": dot.peak,
    } as CSSProperties;
    return (
      <g
        key={`${dot.x}-${dot.y}`}
        className="brand-mark__mdot"
        style={style}
      >
        {dot.ring && (
          <circle
            className="brand-mark__mring"
            cx={dot.x}
            cy={dot.y}
            r={ringRadius}
            fill="none"
            stroke={dot.color}
            strokeWidth="0.95"
          />
        )}
        <circle
          cx={dot.x}
          cy={dot.y}
          r={dot.radius}
          fill={dot.color}
        />
      </g>
    );
  });
}

const COMPACT_DOTS: readonly DotNode[] = (() => {
  const nodes: DotNode[] = [];
  const xs = [5, 12, 68, 75];
  const ys = [16, 25, 34];
  for (const x of xs) {
    for (const y of ys) {
      const inner = x === 12 || x === 68;
      const centerRow = y === 25;
      const shell = inner ? (centerRow ? 0 : 1) : centerRow ? 2 : 3;
      nodes.push({
        x,
        y,
        delaySec: Number((shell * 0.16).toFixed(2)),
        peak: inner ? 0.95 : 0.65,
        radius: inner ? 1.75 : 1.35,
        color: inner || centerRow ? "currentColor" : "rgba(247, 247, 248, 0.65)",
        ring: false,
      });
    }
  }
  return nodes;
})();

/** Full-bleed edge-to-edge acoustic wave backdrop centered on the microphone logo. */
export function AcousticWaveField({ mood = "idle" }: { mood?: BrandMarkMood }) {
  return (
    <svg
      className={`onboard-wave-backdrop brand-mark--animated brand-mark--mood-${mood}`}
      viewBox="-360 -360 720 720"
      aria-hidden="true"
      xmlns="http://www.w3.org/2000/svg"
    >
      <g>{renderDotNodes(ONBOARD_WAVE_DOTS, 2.65)}</g>
    </svg>
  );
}

/** Signature Voxi diamond-lattice microphone with volumetric Minimal Mono soundwaves. */
export function BrandMark({
  className,
  title,
  mood = "idle",
  variant = "compact",
  showDots = true,
  animated = true,
}: BrandMarkProps) {
  const rawId = useId();
  const clipId = `voxi-cap-${rawId.replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const decorative = title === undefined;
  const isWide = variant === "wide";
  const dots = isWide ? WIDE_DOTS : COMPACT_DOTS;

  const classes = [
    className ?? "brand-mark",
    isWide ? "brand-mark--wide" : "brand-mark--compact",
    animated ? "brand-mark--animated" : "",
    `brand-mark--mood-${mood}`,
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <svg
      className={classes}
      viewBox={isWide ? "0 0 360 156" : "0 0 80 64"}
      aria-hidden={decorative ? true : undefined}
      role={decorative ? undefined : "img"}
      aria-label={decorative ? undefined : title}
      xmlns="http://www.w3.org/2000/svg"
    >
      {!decorative && <title>{title}</title>}
      <defs>
        <clipPath id={clipId}>
          <rect x="20" y="7" width="24" height="36" rx="12" />
        </clipPath>
      </defs>

      {/* Volumetric Minimal Mono multi-pulse acoustic dot-wave field */}
      {showDots && <g aria-hidden="true">{renderDotNodes(dots, 2.65)}</g>}

      {/* Original Voxi diamond-lattice condenser microphone */}
      <g transform={isWide ? "translate(148, 46)" : "translate(8, 0)"}>
        <g clipPath={`url(#${clipId})`}>
          <path
            d={LATTICE_PATH}
            fill="none"
            stroke="currentColor"
            strokeWidth="2.1"
            strokeLinecap="round"
          />
        </g>
        <rect
          x="20"
          y="7"
          width="24"
          height="36"
          rx="12"
          fill="none"
          stroke="currentColor"
          strokeWidth="3.6"
        />
        <path
          d={CRADLE_PATH}
          fill="none"
          stroke="currentColor"
          strokeWidth="3.8"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <path
          fill="none"
          stroke="currentColor"
          strokeWidth="4"
          strokeLinecap="round"
          d="M32 51.5 V58 M21 58 H43"
        />
      </g>
    </svg>
  );
}
