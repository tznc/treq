// The Code tab's file browser previews images instead of failing to read
// them as text.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, mod, openTab, settle } from "./helpers.ts";

/** The QA seed's repository (`launch.ts`): in the newest treq-qa-* in tmp. */
function repo(): string {
  const dirs = readdirSync(tmpdir())
    .filter((d) => d.startsWith("treq-qa-"))
    .map((d) => join(tmpdir(), d))
    .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  if (!dirs[0]) throw new Error("no QA fixture");
  return join(dirs[0], "event-bus");
}

test("file images: previews and a broken image", async ({ page }) => {
  const root = resolve(import.meta.dirname, "../../..");
  const assets = join(repo(), "assets");
  mkdirSync(assets, { recursive: true });
  const screenshot = join(root, "assets/screenshots/code.png");
  execFileSync("convert", [screenshot, join(assets, "overview-dark.webp")]);
  copyFileSync(join(root, "src-tauri/icons/128x128.png"), join(assets, "favicon.png"));
  writeFileSync(join(assets, "broken.webp"), "not an image");
  execFileSync("git", ["add", "assets"], { cwd: repo() });

  await home(page);
  await openTab(page, "Code");
  // Any file opens the browser; the picker may not list the new files yet.
  await page.keyboard.press(`${mod}+p`);
  const search = page.getByRole("textbox", { name: "Go to file…" });
  await expect(search).toBeVisible();
  await search.fill("README");
  await settle(page, 1000);
  await page.keyboard.press("Enter");
  const open = async (name: string) => {
    await page.getByRole("button", { name, exact: true }).click();
    await settle(page, 1500);
  };
  await open("assets");

  await open("overview-dark.webp");
  await expect(page.getByRole("img", { name: "overview-dark.webp" })).toBeVisible();
  await capture(page, {
    name: "21-file-images-webp",
    title: "File view: a large WebP",
    expectations: [
      "The WebP is drawn right of the tree, whole and undistorted, scaled down to fit",
      "No 'Couldn't read' error",
    ],
  });

  await open("favicon.png");
  await expect(page.getByRole("img", { name: "favicon.png" })).toBeVisible();
  await capture(page, {
    name: "21-file-images-png",
    title: "File view: a PNG",
    expectations: ["The PNG is centred in the file view, not stretched past its own size"],
  });

  await open("broken.webp");
  await expect(page.getByRole("status", { name: "Couldn't read broken.webp" })).toBeVisible();
  await capture(page, {
    name: "21-file-images-broken",
    title: "File view: a file that is not really a WebP",
    expectations: ["The error says the file is not a valid image, with Retry and Copy error"],
  });
});
