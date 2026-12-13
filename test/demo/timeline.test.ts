import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  DURATION,
  FPS,
  SCENES,
  TRANSITION,
  clipsUsed,
} from "../../web/demo/src/timeline.ts";

const recorder = readFileSync(
  join(import.meta.dirname, "../../e2e/desktop/demo/record.ts"),
  "utf8",
);

describe("demo video timeline", () => {
  it("is the scenes minus the transition overlaps", () => {
    const sum = SCENES.reduce((total, scene) => total + scene.frames, 0);
    expect(DURATION).toBe(sum - TRANSITION * (SCENES.length - 1));
  });

  it("runs 25 to 55 seconds", () => {
    expect(DURATION / FPS).toBeGreaterThanOrEqual(25);
    expect(DURATION / FPS).toBeLessThanOrEqual(55);
  });

  it("gives every scene longer than the transitions into and out of it", () => {
    for (const scene of SCENES)
      expect(scene.frames, scene.id).toBeGreaterThan(TRANSITION * 2);
  });

  it("has unique scene ids", () => {
    const ids = SCENES.map((scene) => scene.id);
    expect(ids).toEqual([...new Set(ids)]);
  });

  it("plays only clips the recorder records, and mostly clips", () => {
    const recorded = [...recorder.matchAll(/r\.start\("([a-z-]+)"\)/g)].map(
      (m) => m[1],
    );
    for (const clip of clipsUsed()) expect(recorded).toContain(clip);
    expect(clipsUsed().length).toBeGreaterThanOrEqual(6);
  });
});
