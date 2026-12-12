import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DURATION,
  FPS,
  SCENES,
  TRANSITION,
} from "./timeline.ts";

test("the composition is the scenes minus the transition overlaps", () => {
  const sum = SCENES.reduce((total, scene) => total + scene.frames, 0);
  assert.equal(DURATION, sum - TRANSITION * (SCENES.length - 1));
});

test("the video runs at most 55 seconds", () => {
  assert.ok(DURATION / FPS <= 55, `${DURATION / FPS}s is too long`);
});

test("every scene outlasts the transitions into and out of it", () => {
  for (const scene of SCENES) {
    assert.ok(scene.frames > TRANSITION * 2, `${scene.id} is too short`);
  }
});

test("scene ids are unique", () => {
  const ids = SCENES.map((scene) => scene.id);
  assert.deepEqual(ids, [...new Set(ids)]);
});
