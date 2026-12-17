// Ctrl/Cmd+Enter in a focused terminal opens a fresh one like it: a shell in
// the same directory, or an agent of the same kind in the same workspace.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { capture, outDir, theme } from "./capture.ts";
import { focusMain, mod, openTab, pickFromMenu, settle } from "./helpers.ts";

// The sidebar names a workspace by its title.
const BRANCH = "feat: keyvalues cache";

/** The sidebar row, drawn before the commit rows that share its name. */
const row = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true }).first();

async function openWorkspace(page: Page, name: string): Promise<void> {
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await expect(row(page, name)).toBeVisible({ timeout: 60_000 });
  await row(page, name).click();
  await expect(page.getByRole("button", { name, exact: true, selected: true }).first()).toBeVisible();
  await settle(page, 800);
}

test.describe.configure({ mode: "serial" });

test("terminal duplicate: shell, then agent", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Open shell");
  await settle(page, 2500);
  const shells = page.getByRole("group", { name: "Shell terminal" });
  await expect(shells).toHaveCount(1);
  await shells.first().click();
  await page.keyboard.press(`${mod}+Enter`);
  await settle(page, 2500);
  await expect(shells).toHaveCount(2);
  await page.keyboard.type("pwd\n");
  await settle(page, 1000);
  await capture(page, {
    name: "25-terminal-duplicate-01-shell",
    title: "After Ctrl+Enter in a shell",
    expectations: [
      "Two Shell columns show, both for feat: keyvalues cache",
      "The new (right) shell has focus and its `pwd` prints the workspace's directory",
      "The first shell shows no stray blank prompt from the shortcut",
    ],
  });

  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Start agent");
  await settle(page, 3000);
  const agent = page.getByRole("group", { name: "Claude 1 terminal" });
  await agent.click();
  await page.keyboard.press(`${mod}+Enter`);
  await settle(page, 3000);
  await expect(page.getByRole("group", { name: "Claude 2 terminal" })).toBeVisible();
  await capture(page, {
    name: "25-terminal-duplicate-02-agent",
    title: "After Ctrl+Enter in an agent",
    expectations: [
      "A second Claude agent column (Claude 2) shows beside Claude 1",
      "Both agent headers name feat: keyvalues cache",
    ],
  });
});

test("terminal duplicate: on the shortcuts sheet", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await page.keyboard.press("Shift+?");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  // The sheet's rows draw as text only: the capture shows the new row.
  await settle(page, 800);
  await capture(page, {
    name: "25-terminal-duplicate-03-sheet",
    title: "Keyboard shortcuts: the Terminal group",
    screen: true,
    rest: false,
    expectations: ["The Terminal group lists 'Duplicate selected terminal' with Ctrl + Enter"],
  });
  await page.keyboard.press("Escape");
});

// The new column slides in from the right as it fades in, over ~220ms: record the
// window around Ctrl+Enter and keep a GIF and a strip of frames from it.
// Xvfb draws a frame every ~100ms, so run with TREQ_E2E_MOTION_SCALE=6 to
// see the slide in slow motion.
test("terminal duplicate: the new column eases in", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Open shell");
  await settle(page, 2500);
  await page.getByRole("group", { name: "Shell terminal" }).first().click();
  await settle(page, 800);

  const slow = Number(process.env.TREQ_E2E_MOTION_SCALE ?? 1);
  const name = `25-terminal-duplicate-04-enter-${slow > 1 ? `x${slow}-` : ""}${theme}`;
  const video = join(outDir, `${name}.mp4`);
  const [x, y, w, h] = windowGeometry();
  // The terminal pane: the window's bottom third.
  const pane = { x, y: y + Math.round(h * 0.64), w, h: Math.round(h * 0.36) };
  mkdirSync(outDir, { recursive: true });
  const ffmpeg = spawn("ffmpeg", [
    "-y", "-loglevel", "error", "-f", "x11grab", "-framerate", "60",
    "-video_size", `${pane.w}x${pane.h}`, "-i", `${process.env.DISPLAY}+${pane.x},${pane.y}`,
    "-pix_fmt", "yuv420p", "-progress", "pipe:1", video,
  ], { stdio: ["pipe", "pipe", "inherit"] });
  const done = new Promise((resolve) => ffmpeg.on("exit", resolve));
  // How much ffmpeg has recorded, in ms, from its progress reports.
  let recorded = 0;
  ffmpeg.stdout.on("data", (chunk: Buffer) => {
    for (const [, us] of chunk.toString().matchAll(/out_time_us=(\d+)/g)) recorded = Number(us) / 1000;
  });
  // A still lead-in, then the key press and the whole transition after it.
  await expect.poll(() => recorded, { timeout: 15_000 }).toBeGreaterThan(400);
  const pressed = recorded;
  await page.keyboard.press(`${mod}+Enter`);
  await expect
    .poll(() => recorded - pressed, { timeout: 30_000 })
    .toBeGreaterThan(900 + 220 * slow);
  ffmpeg.stdin.write("q");
  await done;
  await expect(page.getByRole("group", { name: "Shell terminal" })).toHaveCount(2);

  // From 0.3s: the frames around the key press, at half size.
  const scale = "scale=iw/2:-1:flags=lanczos";
  execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-ss", "0.3", "-i", video,
    "-vf", `fps=30,${scale},split[a][b];[a]palettegen[p];[b][p]paletteuse`,
    join(outDir, `${name}.gif`)]);
  execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-ss", "0.3", "-t", String(0.5 * slow), "-i", video,
    "-vf", `fps=${20 / slow},${scale},tile=1x10:padding=4:color=gray`, "-frames:v", "1",
    join(outDir, `${name}-strip.png`)]);
  writeFileSync(join(outDir, `${name}.json`), JSON.stringify({
    file: `${name}.gif`,
    title: `Ctrl+Enter: the new shell column slides in${slow > 1 ? ` (${slow}× slower)` : ""}`,
    what_to_check: [
      "The new column slides in ~48px from the right while fading in from transparent",
      "The motion is quick (about 220ms) and ends with the column flush with its neighbour",
      "The existing shell does not jump or flash",
    ],
  }, null, 2));
});

/** The repo window's position and size on the X screen. */
function windowGeometry(): [number, number, number, number] {
  const id = execFileSync("xdotool", ["search", "--onlyvisible", "--name", "^Treq - "])
    .toString().trim().split("\n")[0] ?? "";
  const shell = execFileSync("xdotool", ["getwindowgeometry", "--shell", id]).toString();
  const get = (key: string) => Number(shell.match(new RegExp(`${key}=(\\d+)`))?.[1] ?? 0);
  return [get("X"), get("Y"), get("WIDTH"), get("HEIGHT")];
}
