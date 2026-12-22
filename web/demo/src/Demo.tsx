import { linearTiming, type TransitionPresentation, TransitionSeries } from "@remotion/transitions";
import { fade } from "@remotion/transitions/fade";
import { slide } from "@remotion/transitions/slide";
import { wipe } from "@remotion/transitions/wipe";
import type { ReactNode } from "react";
import { Easing } from "remotion";
import "./theme.ts";
import { Agents } from "./scenes/Agents.tsx";
import { End } from "./scenes/End.tsx";
import { Facts } from "./scenes/Facts.tsx";
import { ClipScene, type ClipSceneProps } from "./scenes/ClipScene.tsx";
import { Title } from "./scenes/Title.tsx";
import { SCENES, TRANSITION } from "./timeline.ts";
import type { Track } from "./track.ts";

// On-screen copy for the clip scenes. Claims follow the README's feature
// list; keep them in step when it changes.
const COPY: Record<string, ClipSceneProps> = {
  agent: { eyebrow: "any agent cli", title: "Start an agent from a prompt.", mute: "In a real terminal." },
  isolation: { eyebrow: "workspaces", title: "One checkout per agent.", mute: "Nothing leaks across.", hue: 1 },
  stack: { eyebrow: "stacks", title: "Stack workspaces.", mute: "Rebased when main moves.", hue: 2 },
  review: { eyebrow: "review", title: "Review diffs locally.", mute: "Comment for the agent.", hue: 3 },
  conflicts: { eyebrow: "conflicts", title: "Hand conflicts to an agent.", mute: "As a new commit.", hue: 1 },
  github: { eyebrow: "github", title: "Issues and PRs in the app.", mute: "No tab switching.", hue: 2 },
  send: { eyebrow: "treq send", title: "Agents send artifacts back.", mute: "Open them inline." },
};

function render(id: string, tracks: Record<string, Track>): ReactNode {
  if (id === "agents") return <Agents />;
  if (id === "title") return <Title />;
  if (id === "facts") return <Facts />;
  if (id === "end") return <End />;
  const copy = COPY[id];
  const track = tracks[id];
  if (!copy || !track) throw new Error(`no copy or track for scene ${id}`);
  return <ClipScene {...copy} clip={id} track={track} />;
}

// Cuts cycle through fast slides and wipes, eased hard for a whip feel.
const timing = linearTiming({ durationInFrames: TRANSITION, easing: Easing.bezier(0.7, 0, 0.3, 1) });
// biome-ignore lint/suspicious/noExplicitAny: each presentation has its own props type.
const CUTS: TransitionPresentation<any>[] = [
  slide({ direction: "from-right" }),
  wipe({ direction: "from-left" }),
  slide({ direction: "from-bottom" }),
  wipe({ direction: "from-top-right" }),
  slide({ direction: "from-left" }),
  fade(),
];

export type DemoProps = { tracks: Record<string, Track> };

export function Demo({ tracks }: DemoProps) {
  return (
    <TransitionSeries>
      {SCENES.flatMap((scene, i) => [
        ...(i > 0
          ? [<TransitionSeries.Transition key={`cut-${scene.id}`} presentation={CUTS[i % CUTS.length]!} timing={timing} />]
          : []),
        <TransitionSeries.Sequence key={scene.id} durationInFrames={scene.frames}>
          {render(scene.id, tracks)}
        </TransitionSeries.Sequence>,
      ])}
    </TransitionSeries>
  );
}
