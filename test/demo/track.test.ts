import { describe, expect, it } from "vitest";
import {
  cameraAt,
  clickAge,
  playbackRate,
  pointerAt,
  type Track,
} from "../../web/demo/src/track.ts";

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

describe("demo video track", () => {
  it("interpolates the pointer between samples and holds it at the ends", () => {
    expect(pointerAt(track, -1)).toEqual({ x: 100, y: 100 });
    expect(pointerAt(track, 0.5)).toEqual({ x: 200, y: 300 });
    expect(pointerAt(track, 5)).toEqual({ x: 300, y: 500 });
  });

  it("times a click's ripple from the latest click, while it lasts", () => {
    expect(clickAge(track, 0.9)).toBeNull();
    expect(clickAge(track, 1.25)).toBe(0.25);
    expect(clickAge(track, 3)).toBeNull();
  });

  it("starts wide, zooms onto a focus rect, then eases back out", () => {
    expect(cameraAt(track, 0)).toEqual({ scale: 1, x: 700, y: 450 });
    // Settled on the top-left quarter: twice the size, centered on it.
    expect(cameraAt(track, 3)).toEqual({ scale: 2, x: 350, y: 225 });
    const mid = cameraAt(track, 1.3);
    expect(mid.scale).toBeGreaterThan(1);
    expect(mid.scale).toBeLessThan(2);
    expect(cameraAt(track, 6)).toEqual({ scale: 1, x: 700, y: 450 });
  });

  it("caps the zoom and keeps the view inside the window", () => {
    const tiny: Track = {
      ...track,
      focus: [{ t: 0, rect: [1380, 880, 20, 20] }],
    };
    const cam = cameraAt(tiny, 2);
    expect(cam.scale).toBe(2.2);
    // The view is 1400/2.2 wide; its center stays half that from the edge.
    expect(cam.x).toBe(1400 - 700 / 2.2);
    expect(cam.y).toBe(900 - 450 / 2.2);
  });

  it("speeds a long clip up to fit its scene, never slows one down", () => {
    expect(playbackRate(6, 90, 30)).toBe(2);
    expect(playbackRate(2, 90, 30)).toBe(1);
  });
});
