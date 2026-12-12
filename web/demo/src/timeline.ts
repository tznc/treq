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

const landing = (name: string) => `img/landing/${name}`;

export type Scene = {
  id: string;
  frames: number;
  shots: string[];
};

export const SCENES: Scene[] = [
  { id: "agents", frames: 84, shots: [] },
  { id: "title", frames: 66, shots: [] },
  { id: "app", frames: 96, shots: ["img/code.png"] },
  { id: "isolation", frames: 105, shots: [landing("isolation-left.png"), landing("isolation-right.png")] },
  { id: "stack", frames: 96, shots: [landing("sidebar.png")] },
  { id: "spawn", frames: 105, shots: [landing("spawn-before.png"), landing("spawn-after.png")] },
  { id: "review", frames: 120, shots: [landing("review.png"), landing("code-reviews.png")] },
  { id: "conflicts", frames: 105, shots: [landing("conflict-new-commit.png"), landing("conflict-inplace.png")] },
  { id: "reshape", frames: 96, shots: [landing("move-changes.png"), landing("break-workspace.png")] },
  { id: "github", frames: 96, shots: [landing("github-issues.png"), landing("github.png")] },
  { id: "send", frames: 84, shots: [landing("send-thumb.png"), landing("send-lightbox.png")] },
  { id: "facts", frames: 96, shots: [] },
  { id: "end", frames: 96, shots: [] },
];

export const DURATION =
  SCENES.reduce((total, scene) => total + scene.frames, 0) -
  TRANSITION * (SCENES.length - 1);

/** Every screenshot the video shows, once each, in order. */
export function shotsUsed(): string[] {
  return [...new Set(SCENES.flatMap((s) => s.shots))];
}
