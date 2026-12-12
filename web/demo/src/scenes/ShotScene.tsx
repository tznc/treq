import { AbsoluteFill, useVideoConfig } from "remotion";
import { Backdrop } from "../components/Backdrop.tsx";
import { Headline } from "../components/Headline.tsx";
import { Shot } from "../components/Shot.tsx";
import { Toast } from "../components/Toast.tsx";

export type ShotSceneProps = {
  eyebrow: string;
  title: string;
  mute: string;
  shots: string[];
  /**
   * single: one shot. pair: two side by side. swap: the second lands over the
   * first. tall: the last shot is a tall sidebar, large and bleeding off the
   * bottom, with any first shot beside it.
   */
  layout: "single" | "pair" | "swap" | "tall";
  toast?: string;
  hue?: number;
};

/** A headline top left and one or two screenshots flying in below it. */
export function ShotScene({ eyebrow, title, mute, shots, layout, toast, hue }: ShotSceneProps) {
  const { durationInFrames } = useVideoConfig();
  const [first, second] = shots;
  const tall = shots[shots.length - 1];
  return (
    <AbsoluteFill>
      <Backdrop hue={hue} />
      <Headline eyebrow={eyebrow} title={title} mute={mute} size={72} style={{ position: "absolute", left: 110, top: 80 }} />
      {layout === "single" && first ? (
        <AbsoluteFill style={{ alignItems: "flex-end", justifyContent: "flex-end", padding: "0 110px 70px" }}>
          <Shot src={first} maxWidth={1400} maxHeight={660} delay={4} />
        </AbsoluteFill>
      ) : null}
      {layout === "pair" && first && second ? (
        <AbsoluteFill style={{ flexDirection: "row", gap: 40, alignItems: "flex-end", justifyContent: "center", paddingBottom: 70 }}>
          <Shot src={first} maxWidth={860} maxHeight={680} delay={4} from="left" />
          <Shot src={second} maxWidth={860} maxHeight={680} delay={10} from="right" />
        </AbsoluteFill>
      ) : null}
      {layout === "swap" && first && second ? (
        <>
          <AbsoluteFill style={{ alignItems: "flex-end", justifyContent: "flex-end", padding: "0 420px 90px 0" }}>
            <Shot src={first} maxWidth={1150} maxHeight={660} delay={4} />
          </AbsoluteFill>
          <AbsoluteFill style={{ alignItems: "flex-end", justifyContent: "flex-end", padding: "0 110px 50px 0" }}>
            <Shot src={second} maxWidth={1150} maxHeight={700} delay={Math.round(durationInFrames * 0.42)} from="right" />
          </AbsoluteFill>
        </>
      ) : null}
      {layout === "tall" && tall ? (
        <>
          {shots.length > 1 && first ? (
            <AbsoluteFill style={{ alignItems: "flex-start", justifyContent: "flex-end", padding: "0 0 120px 110px" }}>
              <Shot src={first} maxWidth={1000} maxHeight={420} delay={4} from="left" />
            </AbsoluteFill>
          ) : null}
          <div style={{ position: "absolute", right: 200, top: 120 }}>
            <Shot src={tall} maxWidth={600} maxHeight={1500} delay={shots.length > 1 ? Math.round(durationInFrames * 0.38) : 4} />
          </div>
        </>
      ) : null}
      {toast ? (
        <div style={{ position: "absolute", left: 110, bottom: 110 }}>
          <Toast text={toast} delay={24} />
        </div>
      ) : null}
    </AbsoluteFill>
  );
}
