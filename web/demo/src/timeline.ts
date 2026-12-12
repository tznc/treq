// The demo's script: scene order, length and the screenshots each one shows.
// Plain data (no JSX) so the tests and the asset check read it with node.
// Screenshots are paths under web/static, the Remotion public dir: the
// landing capture (`npm run landing` in e2e/desktop) writes img/landing/*,
// and img/code.png is the committed hero.

export const FPS = 30;
export const WIDTH = 1920;
export const HEIGHT = 1080;
/** Frames each cut overlaps the next scene by. */
export const TRANSITION = 10;

export type Scene = {
  id: string;
  frames: number;
  shots: string[];
};

export const SCENES: Scene[] = [
  { id: "title", frames: 66, shots: [] },
];

export const DURATION =
  SCENES.reduce((total, scene) => total + scene.frames, 0) -
  TRANSITION * (SCENES.length - 1);

/** Every screenshot the video shows, once each, in order. */
export function shotsUsed(): string[] {
  return [...new Set(SCENES.flatMap((s) => s.shots))];
}
