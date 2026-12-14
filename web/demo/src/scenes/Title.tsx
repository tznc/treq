import { AbsoluteFill, Img, spring, staticFile, useCurrentFrame, useVideoConfig } from "remotion";
import { Backdrop } from "../components/Backdrop.tsx";
import { Headline } from "../components/Headline.tsx";
import { C, SANS } from "../theme.ts";

/** The logo and the site's headline. */
export function Title() {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const p = spring({ frame, fps, config: { damping: 11, mass: 0.7 } });
  return (
    <AbsoluteFill>
      <Backdrop hue={1} />
      <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", gap: 48 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 12, transform: `scale(${p})`, opacity: p }}>
          <Img src={staticFile("img/logo.svg")} style={{ width: 120, transform: `rotate(${(1 - p) * -90}deg)` }} />
          <span style={{ fontFamily: SANS, fontSize: 110, fontWeight: 500, color: C.fg, letterSpacing: "-0.04em" }}>treq</span>
        </div>
        <Headline title="One workspace per agent." mute="Rebased when main moves." size={88} align="center" delay={8} />
      </AbsoluteFill>
    </AbsoluteFill>
  );
}
