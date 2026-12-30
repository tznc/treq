import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const src = readFileSync(
  join(import.meta.dirname, "../../.github/workflows/deploy-web.yml"),
  "utf8",
);
const step = (name: string) => {
  const at = src.indexOf(`- name: ${name}\n`);
  expect(at, `step "${name}"`).toBeGreaterThan(-1);
  return at;
};

// The assert checks for the demo video, so it must run after the video is
// rendered or every deploy from main fails.
describe("deploy-web landing-screenshots", () => {
  it("asserts the landing assets after rendering the demo video", () => {
    expect(step("Assert landing screenshots")).toBeGreaterThan(
      step("Render the demo video"),
    );
  });

  it("compresses the screenshots after staging them, before the upload", () => {
    const compress = step("Compress landing screenshots");
    expect(compress).toBeGreaterThan(step("Stage landing screenshots"));
    expect(compress).toBeLessThan(step("Upload landing screenshots"));
  });
});
