import assert from "node:assert/strict";
import { test } from "node:test";
import { path, toTrack } from "./track.ts";

test("path eases from one point to the next and ends on the target", () => {
  const points = path([0, 0], [100, 0], 10);
  assert.equal(points.length, 10);
  assert.deepEqual(points.at(-1), [100, 0]);
  const xs = points.map(([x]) => x);
  const [first = 0, , , , fifth = 0, sixth = 0] = xs;
  assert.deepEqual(xs, [...xs].sort((a, b) => a - b), "never moves backwards");
  // Eased: the first and last steps are shorter than the middle ones.
  assert.ok(first < sixth - fifth);
});

test("path arcs off the straight line, like a hand", () => {
  const points = path([0, 0], [100, 0], 10);
  assert.ok(points.some(([, y]) => Math.abs(y) > 1));
});

test("toTrack makes times relative to the first frame, in seconds", () => {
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
  assert.deepEqual(track.pointer, [
    [0, 1, 1],
    [0.5, 10, 20],
  ]);
  assert.deepEqual(track.clicks, [[0.75, 10, 20]]);
  assert.deepEqual(track.focus, [
    { t: 0, rect: [0, 0, 280, 900] },
    { t: 1, rect: null },
  ]);
  assert.equal(track.duration, 4);
  assert.deepEqual(track.size, [1400, 900]);
});
