import type { CSSProperties } from "react";
import { interpolate, spring, useCurrentFrame, useVideoConfig } from "remotion";
import { C, MONO, SANS } from "../theme.ts";

type Props = {
  eyebrow?: string;
  title: string;
  mute?: string;
  size?: number;
  delay?: number;
  align?: "left" | "center";
  /** Keeps the muted words on the title's line. */
  inline?: boolean;
  style?: CSSProperties;
};

/** Kinetic headline: each word springs up out of a blur, staggered. */
export function Headline({ eyebrow, title, mute, size = 84, delay = 0, align = "left", inline = false, style }: Props) {
  const words = [
    ...title.split(" ").map((text) => ({ text, mute: false })),
    ...(mute ? mute.split(" ").map((text) => ({ text, mute: true })) : []),
  ];
  const breakAt = title.split(" ").length;
  return (
    <div style={{ textAlign: align, ...style }}>
      {eyebrow ? <Eyebrow text={eyebrow} delay={delay} /> : null}
      <div
        style={{
          fontFamily: SANS,
          fontSize: size,
          lineHeight: 1.04,
          letterSpacing: "-0.04em",
          color: C.fg,
          marginTop: eyebrow ? (inline ? 10 : 20) : 0,
        }}
      >
        {words.map((word, i) => (
          <span key={i}>
            {i === breakAt && !inline ? <br /> : null}
            <Word text={word.text} mute={word.mute} delay={delay + 4 + i * 2} />{" "}
          </span>
        ))}
      </div>
    </div>
  );
}

function Word({ text, mute, delay }: { text: string; mute: boolean; delay: number }) {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const p = spring({ frame: frame - delay, fps, config: { damping: 14, mass: 0.6 } });
  return (
    <span
      style={{
        display: "inline-block",
        color: mute ? C.mute : C.fg,
        opacity: interpolate(p, [0, 0.4], [0, 1], { extrapolateRight: "clamp" }),
        transform: `translateY(${(1 - p) * 0.5}em)`,
        filter: `blur(${(1 - p) * 10}px)`,
      }}
    >
      {text}
    </span>
  );
}

export function Eyebrow({ text, delay = 0 }: { text: string; delay?: number }) {
  const frame = useCurrentFrame();
  const shown = Math.floor(interpolate(frame - delay, [0, 14], [0, text.length], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  }));
  return (
    <div style={{ fontFamily: MONO, fontSize: 24, color: C.blueSoft, letterSpacing: "0.02em" }}>
      {text.slice(0, shown)}
    </div>
  );
}
