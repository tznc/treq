import assert from "node:assert/strict";
import { test } from "node:test";
import { cameraAt, clickAge, playbackRate, pointerAt, type Track } from "./track.ts";

const track: Track = {
  duration: 6,
  size: [1400, 900],
  pointer: [
    [0, 100, 100],
    [1, 300, 500],
  ],
  clicks: [[1, 300, 500]],
  focus: [
    { t: 1, rect: [0, 0, 700, 450] },
    { t: 4, rect: null },
  ],
};

test("pointerAt interpolates between samples and holds at the ends", () => {
  assert.deepEqual(pointerAt(track, -1), { x: 100, y: 100 });
  assert.deepEqual(pointerAt(track, 0.5), { x: 200, y: 300 });
  assert.deepEqual(pointerAt(track, 5), { x: 300, y: 500 });
});

test("clickAge is the time since the latest click, while its ripple lasts", () => {
  assert.equal(clickAge(track, 0.9), null);
  assert.equal(clickAge(track, 1.25), 0.25);
  assert.equal(clickAge(track, 3), null);
});

test("cameraAt starts wide, zooms onto a focus rect, then eases back out", () => {
  assert.deepEqual(cameraAt(track, 0), { scale: 1, x: 700, y: 450 });
  // Settled on the top-left quarter: twice the size, centered on it.
  assert.deepEqual(cameraAt(track, 3), { scale: 2, x: 350, y: 225 });
  const mid = cameraAt(track, 1.3);
  assert.ok(mid.scale > 1 && mid.scale < 2, "eases in");
  assert.deepEqual(cameraAt(track, 6), { scale: 1, x: 700, y: 450 });
});

test("cameraAt caps the zoom and keeps the view inside the window", () => {
  const tiny: Track = { ...track, focus: [{ t: 0, rect: [1380, 880, 20, 20] }] };
  const cam = cameraAt(tiny, 2);
  assert.equal(cam.scale, 2.2);
  // The view is 1400/2.2 wide; its center can go no closer to the edge than half that.
  assert.equal(cam.x, 1400 - 700 / 2.2);
  assert.equal(cam.y, 900 - 450 / 2.2);
});

test("playbackRate speeds a long clip up to fit its scene, never slows one down", () => {
  assert.equal(playbackRate(6, 90, 30), 2);
  assert.equal(playbackRate(2, 90, 30), 1);
});
