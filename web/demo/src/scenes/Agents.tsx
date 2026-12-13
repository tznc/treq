import { AbsoluteFill, interpolate, spring, useCurrentFrame, useVideoConfig } from "remotion";
import { Backdrop } from "../components/Backdrop.tsx";
import { Headline } from "../components/Headline.tsx";
import { C, MONO, SANS } from "../theme.ts";

// The agents Treq runs (README "Features").
export const AGENTS = ["Claude Code", "Codex", "Cursor", "Copilot", "Devin", "Gemini"];
const BEAT = 7;

/** Cold open: each agent's name slams in on a beat, then the line. */
export function Agents() {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const flashing = frame < AGENTS.length * BEAT;
  if (flashing) {
    const i = Math.floor(frame / BEAT);
    const t = frame % BEAT;
    return (
      <AbsoluteFill style={{ background: i % 2 ? C.blue : C.bg, alignItems: "center", justifyContent: "center" }}>
        <div
          style={{
            fontFamily: SANS,
            fontSize: 220,
            letterSpacing: "-0.05em",
            color: i % 2 ? C.bg : C.fg,
            transform: `scale(${interpolate(t, [0, BEAT], [1.25, 1])})`,
          }}
        >
          {AGENTS[i]}
        </div>
      </AbsoluteFill>
    );
  }
  const start = AGENTS.length * BEAT;
  return (
    <AbsoluteFill>
      <Backdrop />
      <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", gap: 56 }}>
        <Headline title="Bring any agent." mute="Keep your CLI." size={120} align="center" delay={start - 4} />
        <div style={{ display: "flex", gap: 18 }}>
          {AGENTS.map((name, i) => {
            const p = spring({ frame: frame - start - 6 - i * 2, fps, config: { damping: 12 } });
            return (
              <div
                key={name}
                style={{
                  fontFamily: MONO,
                  fontSize: 28,
                  color: C.fg,
                  padding: "12px 22px",
                  borderRadius: 999,
                  border: `1px solid rgba(59,156,255,0.5)`,
                  background: "rgba(59,156,255,0.1)",
                  opacity: p,
                  transform: `translateY(${(1 - p) * 40}px)`,
                }}
              >
                {name}
              </div>
            );
          })}
        </div>
      </AbsoluteFill>
    </AbsoluteFill>
  );
}
