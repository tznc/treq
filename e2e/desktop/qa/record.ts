// Screen recordings of a transition: the terminal pane, recorded from the X
// screen around one action, kept as a GIF and a strip of frames with what a
// reviewer should check on them. Xvfb draws a frame every ~100ms, so run with
// TREQ_E2E_MOTION_SCALE=6 to see a transition in slow motion.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page } from "@playwright/test";
import { outDir, theme } from "./capture.ts";

/** How many times slower the app runs its transitions. */
export const slow = Number(process.env.TREQ_E2E_MOTION_SCALE ?? 1);

export interface Recording {
  /** `<area>-<NN>-<what>`; the theme and the slow-motion factor are added. */
  name: string;
  title: string;
  expectations: string[];
  /** The transition's length at full speed. */
  ms: number;
}

/** Records the terminal pane while `act` runs, and the transition after it. */
export async function recordPane(page: Page, rec: Recording, act: () => Promise<void>) {
  const name = `${rec.name}-${slow > 1 ? `x${slow}-` : ""}${theme}`;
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
  // A still lead-in, then the action and the whole transition after it.
  await expect.poll(() => recorded, { timeout: 15_000 }).toBeGreaterThan(400);
  await act();
  const acted = recorded;
  await expect.poll(() => recorded - acted, { timeout: 30_000 }).toBeGreaterThan(900 + rec.ms * slow);
  ffmpeg.stdin.write("q");
  await done;

  // From 0.3s: the frames around the action, at half size.
  const scale = "scale=iw/2:-1:flags=lanczos";
  execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-ss", "0.3", "-i", video,
    "-vf", `fps=30,${scale},split[a][b];[a]palettegen[p];[b][p]paletteuse`,
    join(outDir, `${name}.gif`)]);
  execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-ss", "0.3", "-t", String(0.5 * slow), "-i", video,
    "-vf", `fps=${20 / slow},${scale},tile=1x10:padding=4:color=gray`, "-frames:v", "1",
    join(outDir, `${name}-strip.png`)]);
  writeFileSync(join(outDir, `${name}.json`), JSON.stringify({
    file: `${name}.gif`,
    title: `${rec.title}${slow > 1 ? ` (${slow}× slower)` : ""}`,
    what_to_check: rec.expectations,
  }, null, 2));
}

/** The repo window's position and size on the X screen. */
function windowGeometry(): [number, number, number, number] {
  const id = execFileSync("xdotool", ["search", "--onlyvisible", "--name", "^Treq - "])
    .toString().trim().split("\n")[0] ?? "";
  const shell = execFileSync("xdotool", ["getwindowgeometry", "--shell", id]).toString();
  const get = (key: string) => Number(shell.match(new RegExp(`${key}=(\\d+)`))?.[1] ?? 0);
  return [get("X"), get("Y"), get("WIDTH"), get("HEIGHT")];
}
