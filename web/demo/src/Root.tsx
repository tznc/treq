import { Composition, staticFile } from "remotion";
import { Demo, type DemoProps } from "./Demo.tsx";
import { clipsUsed, DURATION, FPS, HEIGHT, WIDTH } from "./timeline.ts";
import type { Track } from "./track.ts";

/** Each clip's track, read before the render starts. */
async function loadTracks(): Promise<DemoProps> {
  const entries = await Promise.all(
    clipsUsed().map(async (id) => {
      const res = await fetch(staticFile(`clips/${id}.json`));
      return [id, (await res.json()) as Track] as const;
    }),
  );
  return { tracks: Object.fromEntries(entries) };
}

export function Root() {
  return (
    <Composition
      id="Demo"
      component={Demo}
      durationInFrames={DURATION}
      fps={FPS}
      width={WIDTH}
      height={HEIGHT}
      defaultProps={{ tracks: {} } satisfies DemoProps}
      calculateMetadata={async () => ({ props: await loadTracks() })}
    />
  );
}
