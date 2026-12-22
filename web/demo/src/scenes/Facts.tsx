import { AbsoluteFill, spring, useCurrentFrame, useVideoConfig } from "remotion";
import { Backdrop } from "../components/Backdrop.tsx";
import { Headline } from "../components/Headline.tsx";
import { C, SANS } from "../theme.ts";

// README "Features" and the security and privacy docs.
const FACTS = [
  "Local by default",
  "No telemetry",
  "Jujutsu under the hood",
  "Git compatible",
  "Apache 2.0",
  "macOS · Windows · Linux",
];

/** The facts slam in one per beat. */
export function Facts() {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  return (
    <AbsoluteFill>
      <Backdrop hue={2} />
      <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", gap: 64 }}>
        <Headline eyebrow="$ treq --facts" title="Your code stays yours." size={96} align="center" />
        <div style={{ display: "grid", gridTemplateColumns: "repeat(3, 480px)", gap: 24 }}>
          {FACTS.map((fact, i) => {
            const p = spring({ frame: frame - 14 - i * 6, fps, config: { damping: 13, mass: 0.5 } });
            return (
              <div
                key={fact}
                style={{
                  fontFamily: SANS,
                  fontSize: 38,
                  color: C.fg,
                  padding: "30px 32px",
                  borderRadius: 16,
                  background: "#16181c",
                  boxShadow: `0 0 0 1px ${C.line}, inset 4px 0 0 ${C.blue}`,
                  opacity: Math.min(1, p * 2),
                  transform: `scale(${1.5 - p * 0.5})`,
                }}
              >
                {fact}
              </div>
            );
          })}
        </div>
      </AbsoluteFill>
    </AbsoluteFill>
  );
}
