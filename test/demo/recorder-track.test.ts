import { describe, expect, it } from "vitest";
import { path, toTrack } from "../../e2e/desktop/demo/track.ts";

describe("demo recorder pointer path", () => {
  it("eases from one point to the next and ends on the target", () => {
    const points = path([0, 0], [100, 0], 10);
    expect(points).toHaveLength(10);
    expect(points.at(-1)).toEqual([100, 0]);
    const xs = points.map(([x]) => x);
    expect(xs, "never moves backwards").toEqual([...xs].sort((a, b) => a - b));
    // Eased: the first step is shorter than a middle one.
    const [first = 0, , , , fifth = 0, sixth = 0] = xs;
    expect(first).toBeLessThan(sixth - fifth);
  });

  it("arcs off the straight line, like a hand", () => {
    const points = path([0, 0], [100, 0], 10);
    expect(points.some(([, y]) => Math.abs(y) > 1)).toBe(true);
  });
});

describe("demo recorder track", () => {
  it("makes times relative to the first frame, in seconds, cut to the clip", () => {
    const track = toTrack(
      {
        pointer: [
          { at: 900, x: 1, y: 1 },
          { at: 1500, x: 10, y: 20 },
          { at: 9000, x: 5, y: 5 },
        ],
        clicks: [{ at: 1750, x: 10, y: 20 }],
        focus: [
          { at: 1000, rect: [0, 0, 280, 900] },
          { at: 2000, rect: null },
        ],
      },
      { startMs: 1000, duration: 4 },
    );
    expect(track).toEqual({
      duration: 4,
      size: [1400, 900],
      pointer: [
        [0, 1, 1],
        [0.5, 10, 20],
      ],
      clicks: [[0.75, 10, 20]],
      focus: [
        { t: 0, rect: [0, 0, 280, 900] },
        { t: 1, rect: null },
      ],
    });
  });
});
