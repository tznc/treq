import { AbsoluteFill, Img, interpolate, spring, staticFile, useCurrentFrame, useVideoConfig } from "remotion";
import { Backdrop } from "../components/Backdrop.tsx";
import { Headline } from "../components/Headline.tsx";
import { C, MONO, SANS } from "../theme.ts";

/** Logo, line and URL. */
export function End() {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const p = spring({ frame, fps, config: { damping: 12 } });
  const url = spring({ frame: frame - 24, fps, config: { damping: 14 } });
  return (
    <AbsoluteFill>
      <Backdrop hue={3} />
      <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", gap: 44 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 16, transform: `scale(${0.6 + p * 0.4})`, opacity: p }}>
          <Img src={staticFile("img/logo.svg")} style={{ width: 150 }} />
          <span style={{ fontFamily: SANS, fontSize: 150, fontWeight: 500, color: C.fg, letterSpacing: "-0.04em" }}>treq</span>
        </div>
        <Headline title="Free and open source." mute="Bring your own agent." size={64} align="center" delay={8} />
        <div
          style={{
            fontFamily: MONO,
            fontSize: 44,
            color: C.blue,
            padding: "16px 36px",
            borderRadius: 12,
            border: `2px solid ${C.blue}`,
            opacity: url,
            transform: `translateY(${interpolate(url, [0, 1], [30, 0])}px)`,
          }}
        >
          treq.dev
        </div>
      </AbsoluteFill>
    </AbsoluteFill>
  );
}
