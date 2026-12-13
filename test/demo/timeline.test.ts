import { describe, expect, it } from "vitest";
import {
  DURATION,
  FPS,
  SCENES,
  TRANSITION,
} from "../../web/demo/src/timeline.ts";

describe("demo video timeline", () => {
  it("is the scenes minus the transition overlaps", () => {
    const sum = SCENES.reduce((total, scene) => total + scene.frames, 0);
    expect(DURATION).toBe(sum - TRANSITION * (SCENES.length - 1));
  });

  it("runs at most 55 seconds", () => {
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
});
