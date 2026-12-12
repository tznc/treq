import type { CSSProperties } from "react";
import { Img, interpolate, spring, staticFile, useCurrentFrame, useVideoConfig } from "remotion";
import { C } from "../theme.ts";

type Props = {
  src: string;
  /** Box the screenshot is fitted into, keeping its aspect ratio. */
  maxWidth: number;
  maxHeight: number;
  delay?: number;
  /** Where it flies in from: a direction and a tilt. */
  from?: "below" | "left" | "right";
  style?: CSSProperties;
};

/** A screenshot in the site's lit frame, flying in with a 3D settle and a slow push-in. */
export function Shot({ src, maxWidth, maxHeight, delay = 0, from = "below", style }: Props) {
  const frame = useCurrentFrame();
  const { fps, durationInFrames } = useVideoConfig();
  const p = spring({ frame: frame - delay, fps, config: { damping: 16, mass: 0.8 } });
  const push = interpolate(frame, [delay, durationInFrames], [1, 1.045], { extrapolateLeft: "clamp" });
  const dx = from === "left" ? -1 : from === "right" ? 1 : 0;
  const transform = [
    `perspective(1800px)`,
    `translate(${dx * (1 - p) * 500}px, ${dx === 0 ? (1 - p) * 260 : 0}px)`,
    `rotateX(${dx === 0 ? (1 - p) * 24 : 0}deg)`,
    `rotateY(${-dx * (1 - p) * 28}deg)`,
    `scale(${(0.86 + p * 0.14) * push})`,
  ].join(" ");
  return (
    <div
      style={{
        padding: 18,
        borderRadius: 22,
        background: "linear-gradient(180deg, rgba(59,156,255,0.32), rgba(59,156,255,0.06))",
        boxShadow: "0 40px 120px -30px rgba(0,0,0,0.8)",
        opacity: interpolate(p, [0, 0.3], [0, 1], { extrapolateRight: "clamp" }),
        transform,
        ...style,
      }}
    >
      <Img
        src={staticFile(src)}
        style={{
          display: "block",
          maxWidth,
          maxHeight,
          width: "auto",
          height: "auto",
          borderRadius: 10,
          border: `1px solid ${C.line}`,
        }}
      />
    </div>
  );
}
