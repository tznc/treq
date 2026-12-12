import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  DURATION,
  FPS,
  SCENES,
  TRANSITION,
  clipsUsed,
} from "./timeline.ts";

const recorder = readFileSync(new URL("../../../e2e/desktop/demo/record.ts", import.meta.url), "utf8");

test("the composition is the scenes minus the transition overlaps", () => {
  const sum = SCENES.reduce((total, scene) => total + scene.frames, 0);
  assert.equal(DURATION, sum - TRANSITION * (SCENES.length - 1));
});

test("the video runs 25 to 55 seconds", () => {
  assert.ok(DURATION / FPS >= 25, `${DURATION / FPS}s is too short`);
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

test("every clip is one the recorder records", () => {
  const recorded = [...recorder.matchAll(/r\.start\("([a-z-]+)"\)/g)].map((m) => m[1]);
  for (const clip of clipsUsed()) assert.ok(recorded.includes(clip), `${clip} is not recorded by npm run demo`);
  assert.ok(clipsUsed().length >= 6, "most of the video is the app in use");
});
