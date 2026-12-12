import { linearTiming, type TransitionPresentation, TransitionSeries } from "@remotion/transitions";
import { fade } from "@remotion/transitions/fade";
import { slide } from "@remotion/transitions/slide";
import { wipe } from "@remotion/transitions/wipe";
import type { ReactNode } from "react";
import { Easing } from "remotion";
import "./theme.ts";
import { Title } from "./scenes/Title.tsx";
import { SCENES, TRANSITION } from "./timeline.ts";

function render(id: string, shots: string[]): ReactNode {
  if (id === "title") return <Title />;
  throw new Error(`no scene ${id} (${shots.length} shots)`);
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
