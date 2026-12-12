import { AbsoluteFill, interpolate, useCurrentFrame, useVideoConfig } from "remotion";
import { C } from "../theme.ts";

/** Dark stage with a slow-drifting blue glow and the site's branch lines. */
export function Backdrop({ hue = 0 }: { hue?: number }) {
  const frame = useCurrentFrame();
  const { width, height } = useVideoConfig();
  const x = 70 + Math.sin((frame + hue * 40) / 60) * 12;
  const y = 30 + Math.cos((frame + hue * 40) / 75) * 10;
  return (
    <AbsoluteFill style={{ background: C.bg }}>
      <AbsoluteFill
        style={{
          background: `radial-gradient(60% 70% at ${x}% ${y}%, rgba(59,156,255,0.22), transparent 70%)`,
        }}
      />
      <BranchLines width={width} height={height} />
    </AbsoluteFill>
  );
}

/** Three rounded rails drawing in from the top right, as in the site's hero. */
function BranchLines({ width, height }: { width: number; height: number }) {
  const frame = useCurrentFrame();
  const rails = [0, 1, 2];
  return (
    <svg width={width} height={height} style={{ position: "absolute", opacity: 0.4 }}>
      {rails.map((i) => {
        const inset = i * 26;
        const left = width * 0.8 + inset;
        const top = 64 + inset;
        const d = `M ${width + 20} ${top} H ${left + 120} Q ${left} ${top} ${left} ${top + 120} V ${height + 20}`;
        const draw = interpolate(frame, [i * 3, 24 + i * 3], [1, 0], {
          extrapolateLeft: "clamp",
          extrapolateRight: "clamp",
        });
        return (
          <path
            key={i}
            d={d}
            fill="none"
            stroke={C.blue}
            strokeOpacity={1 - i * 0.28}
            strokeWidth={10}
            strokeLinecap="round"
            pathLength={1}
            strokeDasharray={1}
            strokeDashoffset={draw}
          />
        );
      })}
    </svg>
  );
}
