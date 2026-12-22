import { AbsoluteFill, OffthreadVideo, spring, staticFile, useCurrentFrame, useVideoConfig } from "remotion";
import { Backdrop } from "../components/Backdrop.tsx";
import { Headline } from "../components/Headline.tsx";
import { Pointer } from "../components/Pointer.tsx";
import { cameraAt, clickAge, playbackRate, pointerAt, type Track } from "../track.ts";

export type ClipSceneProps = {
  eyebrow: string;
  title: string;
  mute: string;
  hue?: number;
};

/** Frames the clip's last frame holds before the cut. */
const TAIL = 12;

/**
 * A recorded clip of the app in a lit window under a headline, sped up to fit
 * the scene. The camera zooms onto what the recording focused on, and the
 * pointer is drawn from the recorded track.
 */
export function ClipScene({ clip, track, eyebrow, title, mute, hue }: ClipSceneProps & { clip: string; track: Track }) {
  const frame = useCurrentFrame();
  const { fps, durationInFrames } = useVideoConfig();
  const [width, height] = track.size;
  const rate = playbackRate(track.duration, durationInFrames - TAIL, fps);
  const t = Math.min(track.duration, (frame / fps) * rate);
  const cam = cameraAt(track, t);
  const pointer = pointerAt(track, t);
  const enter = spring({ frame, fps, config: { damping: 16, mass: 0.7 } });
  return (
    <AbsoluteFill>
      <Backdrop hue={hue} />
      <Headline eyebrow={eyebrow} title={title} mute={mute} inline size={50} style={{ position: "absolute", left: 260, top: 28 }} />
      <div
        style={{
          position: "absolute",
          left: 260,
          top: 150,
          width,
          height,
          borderRadius: 14,
          overflow: "hidden",
          border: "1px solid rgba(255,255,255,0.14)",
          boxShadow: "0 40px 120px rgba(0,0,0,0.6), 0 0 80px rgba(59,156,255,0.12)",
          opacity: enter,
          transform: `translateY(${(1 - enter) * 80}px) scale(${0.94 + enter * 0.06})`,
        }}
      >
        <div
          style={{
            position: "absolute",
            width,
            height,
            transformOrigin: "0 0",
            transform: `translate(${width / 2 - cam.x * cam.scale}px, ${height / 2 - cam.y * cam.scale}px) scale(${cam.scale})`,
          }}
        >
          <OffthreadVideo src={staticFile(`clips/${clip}.mp4`)} playbackRate={rate} muted style={{ width, height }} />
          <Pointer x={pointer.x} y={pointer.y} scale={cam.scale} clickAge={clickAge(track, t)} />
        </div>
      </div>
    </AbsoluteFill>
  );
}
