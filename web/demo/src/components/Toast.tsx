import { interpolate, spring, useCurrentFrame, useVideoConfig } from "remotion";
import { C, MONO, SANS } from "../theme.ts";

/** The site hero's rebase toast: a label, a filling bar, then "done". */
export function Toast({ text, delay = 0 }: { text: string; delay?: number }) {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const p = spring({ frame: frame - delay, fps, config: { damping: 13 } });
  const fill = interpolate(frame - delay, [6, 40], [0, 1], { extrapolateLeft: "clamp", extrapolateRight: "clamp" });
  const done = fill >= 1;
  return (
    <div
      style={{
        width: 560,
        padding: "22px 26px",
        borderRadius: 14,
        background: "#16181c",
        boxShadow: `0 30px 80px -20px rgba(0,0,0,0.8), 0 0 0 1px ${C.line}`,
        transform: `translateY(${(1 - p) * 120}px) scale(${0.9 + p * 0.1})`,
        opacity: p,
      }}
    >
      <div style={{ display: "flex", justifyContent: "space-between", fontFamily: SANS, fontSize: 28, color: C.fg }}>
        <span>{text}</span>
        <span style={{ fontFamily: MONO, fontSize: 22, color: done ? C.ok : C.mute }}>{done ? "done" : "…"}</span>
      </div>
      <div style={{ marginTop: 16, height: 6, borderRadius: 3, background: "#2a2d33", overflow: "hidden" }}>
        <div style={{ width: `${fill * 100}%`, height: "100%", background: done ? C.ok : C.blue }} />
      </div>
    </div>
  );
}
