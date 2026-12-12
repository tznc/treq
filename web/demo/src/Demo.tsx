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
import { ShotScene, type ShotSceneProps } from "./scenes/ShotScene.tsx";
import { Title } from "./scenes/Title.tsx";
import { SCENES, TRANSITION } from "./timeline.ts";

// On-screen copy for the screenshot scenes. Claims follow the README's
// feature list; keep them in step when it changes.
const COPY: Record<string, Omit<ShotSceneProps, "shots">> = {
  app: { eyebrow: "stacking agent development environment", title: "Every agent, side by side.", mute: "Each in a real terminal.", layout: "single" },
  isolation: { eyebrow: "workspaces", title: "One checkout per agent.", mute: "No agent touches another's files.", layout: "pair", hue: 1 },
  stack: { eyebrow: "stacks", title: "Stack workspaces.", mute: "Treq rebases them when main moves.", layout: "tall", toast: "Rebased 2 workspaces onto main", hue: 2 },
  spawn: { eyebrow: "treq agent", title: "Agents spawn agents.", mute: "Each into its own workspace.", layout: "tall", hue: 3 },
  review: { eyebrow: "review", title: "Review diffs locally.", mute: "Send line comments to the agent.", layout: "swap" },
  conflicts: { eyebrow: "conflicts", title: "Hand conflicts to an agent.", mute: "As a new commit, or in place.", layout: "swap", hue: 1 },
  reshape: { eyebrow: "move changes", title: "Reshape work with a prompt.", mute: "Move changes. Break up a workspace.", layout: "pair", hue: 2 },
  github: { eyebrow: "github", title: "Issues and PRs in the app.", mute: "Start an agent from an issue.", layout: "swap", hue: 3 },
  send: { eyebrow: "treq send", title: "Agents send artifacts back.", mute: "Review them where you work.", layout: "swap" },
};

function render(id: string, shots: string[]): ReactNode {
  if (id === "agents") return <Agents />;
  if (id === "title") return <Title />;
  if (id === "facts") return <Facts />;
  if (id === "end") return <End />;
  const copy = COPY[id];
  if (!copy) throw new Error(`no copy for scene ${id}`);
  return <ShotScene {...copy} shots={shots} />;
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

export function Demo() {
  return (
    <TransitionSeries>
      {SCENES.flatMap((scene, i) => [
        ...(i > 0
          ? [<TransitionSeries.Transition key={`cut-${scene.id}`} presentation={CUTS[i % CUTS.length]!} timing={timing} />]
          : []),
        <TransitionSeries.Sequence key={scene.id} durationInFrames={scene.frames}>
          {render(scene.id, scene.shots)}
        </TransitionSeries.Sequence>,
      ])}
    </TransitionSeries>
  );
}
