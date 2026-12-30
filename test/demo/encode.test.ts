import { describe, expect, it } from "vitest";
import { clipArgs } from "../../e2e/desktop/demo/encode.ts";
import demo from "../../web/demo/package.json" with { type: "json" };

describe("demo clip encode", () => {
  const args = clipArgs("in.mkv", "out.mp4", 30);

  // Deploy Web records on Ubuntu 22.04, whose ffmpeg is 4.4: -fps_mode is 5.1+.
  it("makes a 30 fps clip from 0 with filters ffmpeg 4.4 has", () => {
    expect(args).not.toContain("-fps_mode");
    expect(args[args.indexOf("-vf") + 1]).toBe("setpts=PTS-STARTPTS,fps=30");
  });

  it("reads the recording and writes the clip", () => {
    expect(args[args.indexOf("-i") + 1]).toBe("in.mkv");
    expect(args.at(-1)).toBe("out.mp4");
  });
});

// CRF 20 made it 9 MB, most of the landing-screenshots artifact.
describe("demo site encode", () => {
  it("compresses to at least CRF 28", () => {
    expect(
      Number(demo.scripts.encode.match(/-crf (\d+)/)?.[1]),
    ).toBeGreaterThanOrEqual(28);
  });
});
