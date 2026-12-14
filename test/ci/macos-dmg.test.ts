import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const ROOT = join(import.meta.dirname, "../..");
const conf = JSON.parse(
  readFileSync(join(ROOT, "src-tauri/tauri.conf.json"), "utf8"),
);
const release = readFileSync(
  join(ROOT, ".github/workflows/release.yml"),
  "utf8",
);

// The DMG window layout (background, icon positions) is written by a Finder
// AppleScript that tauri-bundler skips when CI=true unless told otherwise.
describe("macOS DMG", () => {
  const dmg = conf.bundle?.macOS?.dmg;

  it("has a background image that exists", () => {
    expect(dmg?.background).toBeTruthy();
    expect(existsSync(join(ROOT, "src-tauri", dmg.background))).toBe(true);
  });

  it("positions the app and Applications link", () => {
    expect(dmg?.windowSize).toBeTruthy();
    expect(dmg?.appPosition).toBeTruthy();
    expect(dmg?.applicationFolderPosition).toBeTruthy();
  });

  it("runs the Finder layout step in the release build", () => {
    expect(release).toMatch(/TAURI_BUNDLER_DMG_IGNORE_CI:\s*"true"/);
  });
});
