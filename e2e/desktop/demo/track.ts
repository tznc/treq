// The pointer path the recorder drives and the track it writes beside each
// clip: where the pointer was, where it clicked and which part of the window
// the video should zoom onto, in seconds from the clip's first frame and in
// the window's logical pixels. web/demo/src/track.ts reads it.

export type Point = [x: number, y: number];
export type Rect = [x: number, y: number, width: number, height: number];
type Sample = { at: number; x: number; y: number };

/** What the recorder logs while it records, at wall-clock milliseconds. */
export type Log = {
  pointer: Sample[];
  clicks: Sample[];
  focus: { at: number; rect: Rect | null }[];
};

export type Track = {
  duration: number;
  size: [number, number];
  pointer: [t: number, x: number, y: number][];
  clicks: [t: number, x: number, y: number][];
  focus: { t: number; rect: Rect | null }[];
};

const easeInOut = (t: number) => (t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2);

/**
 * `steps` points from `from` (excluded) to `to`, eased in and out and bowed
 * slightly to one side, as a hand moves a mouse.
 */
export function path(from: Point, to: Point, steps: number): Point[] {
  const [dx, dy] = [to[0] - from[0], to[1] - from[1]];
  const bow = 0.08;
  return Array.from({ length: steps }, (_, i) => {
    if (i === steps - 1) return to;
    const t = (i + 1) / steps;
    const e = easeInOut(t);
    const side = Math.sin(Math.PI * t) * bow;
    return [from[0] + dx * e - dy * side, from[1] + dy * e + dx * side];
  });
}

const sec = (ms: number) => Math.round(ms) / 1000;

/** The log, relative to the clip's first frame at `startMs`, cut to its length. */
export function toTrack(log: Log, { startMs, duration }: { startMs: number; duration: number }): Track {
  const rel = (at: number) => sec(Math.max(0, at - startMs));
  const inClip = ({ at }: { at: number }) => at - startMs <= duration * 1000;
  const xy = (s: Sample): [number, number, number] => [rel(s.at), Math.round(s.x), Math.round(s.y)];
  return {
    duration,
    size: [1400, 900],
    pointer: log.pointer.filter(inClip).map(xy),
    clicks: log.clicks.filter(inClip).map(xy),
    focus: log.focus.filter(inClip).map((f) => ({ t: rel(f.at), rect: f.rect })),
  };
}
