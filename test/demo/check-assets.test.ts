import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, renameSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

const script = join(
  import.meta.dirname,
  "../../web/demo/scripts/check-assets.ts",
);
// Gitignored, so a fresh checkout (Deploy Web) has none.
const video = join(import.meta.dirname, "../../web/static/video");
const aside = join(mkdtempSync(join(tmpdir(), "demo-video-")), "video");

describe("demo check-assets", () => {
  beforeEach(() => {
    if (existsSync(video)) renameSync(video, aside);
  });
  afterEach(() => {
    if (existsSync(aside)) {
      rmSync(video, { recursive: true, force: true });
      renameSync(aside, video);
    }
  });

  // `npm run encode` and `npm run poster` write there; ffmpeg won't make it.
  it("makes web/static/video for the render, clips or not", () => {
    spawnSync(process.execPath, [script]);
    expect(existsSync(video)).toBe(true);
  });
});
