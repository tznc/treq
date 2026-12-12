import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  DURATION,
  FPS,
  SCENES,
  TRANSITION,
  shotsUsed,
} from "./timeline.ts";

const landing: string[] = JSON.parse(
  readFileSync(
    new URL("../../src/data/landing-screenshots.json", import.meta.url),
    "utf8",
  ),
);

test("the composition is the scenes minus the transition overlaps", () => {
  const sum = SCENES.reduce((total, scene) => total + scene.frames, 0);
  assert.equal(DURATION, sum - TRANSITION * (SCENES.length - 1));
});

test("the video runs at most 45 seconds", () => {
  assert.ok(DURATION / FPS <= 45, `${DURATION / FPS}s is too long`);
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

test("every shot comes from the landing capture or the committed hero", () => {
  for (const shot of shotsUsed()) {
    if (shot === "img/code.png") continue;
    const name = shot.replace(/^img\/landing\//, "");
    assert.ok(landing.includes(name), `${shot} is not captured by npm run landing`);
  }
});
