// Reads a recorded clip's track (e2e/desktop/demo/track.ts writes it): where
// the pointer is, how long ago it clicked and where the camera looks, at a
// time in seconds from the clip's first frame.

type Rect = [x: number, y: number, width: number, height: number];

export type Track = {
  duration: number;
  size: [number, number];
  pointer: [t: number, x: number, y: number][];
  clicks: [t: number, x: number, y: number][];
  focus: { t: number; rect: Rect | null }[];
};

export type Camera = { scale: number; x: number; y: number };

/** How far the camera zooms in, at most. */
export const MAX_ZOOM = 2.2;
/** How long the camera takes to move to a new focus, in seconds. */
const MOVE = 0.7;
/** How long a click's ripple lasts, in seconds. */
const RIPPLE = 0.6;

export function pointerAt({ pointer }: Track, t: number): { x: number; y: number } {
  const next = pointer.findIndex(([at]) => at > t);
  const [, x, y] = next === -1 ? pointer.at(-1)! : pointer[next]!;
  if (next <= 0) return { x, y };
  const [t0, x0, y0] = pointer[next - 1]!;
  const [t1] = pointer[next]!;
  const k = (t - t0) / (t1 - t0);
  return { x: x0 + (x - x0) * k, y: y0 + (y - y0) * k };
}

export function clickAge({ clicks }: Track, t: number): number | null {
  const last = clicks.filter(([at]) => at <= t).at(-1);
  if (!last) return null;
  const age = t - last[0];
  return age < RIPPLE ? age : null;
}

function frame([width, height]: [number, number], rect: Rect | null): Camera {
  if (!rect) return { scale: 1, x: width / 2, y: height / 2 };
  const [x, y, w, h] = rect;
  const scale = Math.max(1, Math.min(MAX_ZOOM, width / w, height / h));
  const clamp = (v: number, size: number) => Math.min(size - size / 2 / scale, Math.max(size / 2 / scale, v));
  return { scale, x: clamp(x + w / 2, width), y: clamp(y + h / 2, height) };
}

const easeInOut = (t: number) => (t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2);

/** The camera at `t`: on the latest focus, easing over from the one before. */
export function cameraAt(track: Track, t: number): Camera {
  const i = track.focus.filter((f) => f.t <= t).length - 1;
  const to = frame(track.size, i === -1 ? null : track.focus[i]!.rect);
  if (i === -1) return to;
  const from = frame(track.size, i === 0 ? null : track.focus[i - 1]!.rect);
  const k = easeInOut(Math.min(1, (t - track.focus[i]!.t) / MOVE));
  const mix = (a: number, b: number) => a + (b - a) * k;
  return { scale: mix(from.scale, to.scale), x: mix(from.x, to.x), y: mix(from.y, to.y) };
}

/** The speed that fits a clip of `duration` seconds into `frames`; never slower than real time. */
export function playbackRate(duration: number, frames: number, fps: number): number {
  return Math.max(1, duration / (frames / fps));
}
