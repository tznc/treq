// Records the demo video's clips: the app on the landing seed (landing/launch.ts),
// driven with the real X pointer and keyboard (xdotool) while ffmpeg grabs
// the screen. Each clip is an MP4 and a track (track.ts): the pointer's path,
// its clicks and the parts of the window the video zooms onto. The video
// draws its own pointer from the track, so the grab leaves the X cursor out.
// A plain script, like landing/capture.ts (`npm run demo`); needs an X display
// (xvfb-run), ffmpeg and xdotool. Writes to web/demo/public/clips/ (or `DEMO_OUT`).
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, expect as baseExpect, type Locator, type Page } from "@playwright/test";
import { port } from "../env.ts";
import { fixture } from "../fixture.ts";
import { serverUp } from "../harness.ts";
import { CACHE, CACHE_EDIT, FEED_SRC, MARKETING, writeInWorkspace } from "../landing/seed.ts";
import { type Log, type Point, type Rect, path, toTrack } from "./track.ts";

const here = dirname(fileURLToPath(import.meta.url));
const outDir = resolve(process.env.DEMO_OUT ?? join(here, "../../../web/demo/public/clips"));
const raw = mkdtempSync(join(tmpdir(), "treq-demo-"));
/** `DEMO_ONLY=send,agent` re-records just those; the others still run, unrecorded, for their state. */
const only = process.env.DEMO_ONLY?.split(",");
const expect = baseExpect.configure({ timeout: 20_000 });
/** Screen pixels per window pixel: the app runs at GDK_SCALE=2. */
const SCALE = 2;
const FPS = 30;
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const xdo = (...args: string[]) => execFileSync("xdotool", args);

/** Drives the pointer and keyboard while ffmpeg records one clip. */
class Recorder {
  private at: Point = [700, 860];
  private log: Log = { pointer: [], clicks: [], focus: [] };
  private ffmpeg: ChildProcess | undefined;
  private id = "";
  private skip = false;

  async start(id: string): Promise<void> {
    this.id = id;
    this.skip = only !== undefined && !only.includes(id);
    if (this.skip) return;
    this.log = { pointer: [], clicks: [], focus: [{ at: Date.now(), rect: null }] };
    this.ffmpeg = spawn(
      "ffmpeg",
      // -copyts keeps x11grab's wall-clock timestamps, which the track lines up with.
      ["-v", "error", "-y", "-f", "x11grab", "-draw_mouse", "0", "-framerate", String(FPS),
        "-video_size", `${1400 * SCALE}x${900 * SCALE}`, "-i", `${process.env.DISPLAY}+0,0`,
        "-c:v", "libx264", "-preset", "ultrafast", "-crf", "10", "-copyts", join(raw, `${id}.mkv`)],
      { stdio: ["pipe", "inherit", "inherit"] },
    );
    await sleep(600);
    this.sample();
  }

  private sample(): void {
    this.log.pointer.push({ at: Date.now(), x: this.at[0], y: this.at[1] });
  }

  /** The center of `target`; a hover-only control has a box before it shows. */
  async point(target: Locator | Point): Promise<Point> {
    if (Array.isArray(target)) return target;
    const box = await target.boundingBox();
    if (!box) throw new Error(`${target} is not on screen`);
    return [box.x + box.width / 2, box.y + box.height / 2];
  }

  /** Glides the pointer to `target`, about 60 moves a second. */
  async move(target: Locator | Point, ms = 650): Promise<void> {
    const to = await this.point(target);
    for (const p of path(this.at, to, Math.max(2, Math.round(ms / 16)))) {
      const t = Date.now();
      xdo("mousemove", String(Math.round(p[0] * SCALE)), String(Math.round(p[1] * SCALE)));
      this.at = p;
      this.sample();
      await sleep(Math.max(0, 16 - (Date.now() - t)));
    }
  }

  async click(target: Locator | Point, { button = 1, ms = 650 } = {}): Promise<void> {
    await this.move(target, ms);
    await sleep(140);
    xdo("click", String(button));
    this.log.clicks.push({ at: Date.now(), x: this.at[0], y: this.at[1] });
    await sleep(220);
  }

  /** Types into the control a real click focused, a key at a time. */
  async type(text: string, delay = 45): Promise<void> {
    xdo("type", "--delay", String(delay), text);
  }

  async key(name: string): Promise<void> {
    xdo("key", name);
  }

  /** Points the video's camera at `target` (padded), or back at the whole window. */
  async focus(target: Locator | Rect | null, pad = 24): Promise<void> {
    let rect: Rect | null = null;
    if (Array.isArray(target)) rect = target;
    else if (target) {
      const box = await target.boundingBox();
      if (!box) throw new Error(`${target} is not on screen`);
      rect = [box.x - pad, box.y - pad, box.width + 2 * pad, box.height + 2 * pad];
    }
    this.log.focus.push({ at: Date.now(), rect });
  }

  hold(ms: number): Promise<void> {
    return sleep(ms);
  }

  /** Stops the grab and writes `<id>.mp4` and `<id>.json`, both starting at the first frame. */
  async stop(): Promise<void> {
    if (this.skip) return;
    const ffmpeg = this.ffmpeg;
    if (!ffmpeg?.stdin) throw new Error(`${this.id} is not recording`);
    ffmpeg.stdin.end("q");
    await once(ffmpeg, "exit");
    const mkv = join(raw, `${this.id}.mkv`);
    const pts = execFileSync("ffprobe", ["-v", "error", "-select_streams", "v",
      "-show_entries", "packet=pts_time", "-of", "csv=p=0", mkv]).toString().trim().split("\n").map(Number);
    const startMs = Math.min(...pts) * 1000;
    const duration = Math.round((Math.max(...pts) - Math.min(...pts)) * 1000 + 1000 / FPS) / 1000;
    execFileSync("ffmpeg", ["-v", "error", "-y", "-i", mkv, "-vf", "setpts=PTS-STARTPTS", "-fps_mode", "cfr",
      "-r", String(FPS), "-c:v", "libx264", "-preset", "fast", "-crf", "16", "-pix_fmt", "yuv420p",
      "-movflags", "+faststart", join(outDir, `${this.id}.mp4`)]);
    const track = toTrack(this.log, { startMs, duration });
    writeFileSync(join(outDir, `${this.id}.json`), `${JSON.stringify(track)}\n`);
    console.log(`[demo] ${this.id}: ${duration}s`);
  }
}

// The fake `gh` PR titles; untitled workspaces take them on the first PR poll.
const PR_TITLES: Record<string, string> = {
  [MARKETING]: "feat: handle empty event messages",
  [CACHE]: "feat: keyvalues cache",
};

/** A workspace's sidebar row: its branch until the PR poll, then its PR title. */
function row(page: Page, branch: string | RegExp, options: { selected?: boolean } = {}) {
  const byBranch = page.getByRole("button", { name: branch, exact: true, ...options });
  const title = typeof branch === "string" ? PR_TITLES[branch] : undefined;
  if (!title) return byBranch;
  const byTitle = page
    .getByRole("button", { name: title, exact: true, ...options })
    .filter({ has: page.getByTestId(/^workspace-\d+-title$/) });
  return byBranch.or(byTitle);
}

const tab = (page: Page, name: string) => page.getByRole("tab", { name });
const file = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

/** Regions of the 1400x900 window. */
const SIDEBAR: Rect = [0, 0, 280, 560];
const AGENT_PANE: Rect = [830, 590, 570, 310];
const CHANGES: Rect = [280, 102, 1120, 759];

async function record(page: Page): Promise<void> {
  const r = new Recorder();
  await page.setViewportSize({ width: 1400, height: 900 });
  await expect(row(page, MARKETING)).toBeVisible({ timeout: 30_000 });
  await sleep(3000);

  // GitHub: issues, then pull requests, in the app.
  await r.start("github");
  await r.click(page.getByRole("button", { name: "GitHub", exact: true }));
  await expect(page.getByText("Empty event payloads drop the Discord body")).toBeVisible();
  await r.focus([280, 0, 760, 420]);
  await r.move(page.getByText("Empty event payloads drop the Discord body"), 900);
  await r.hold(700);
  await r.click([422, 62]); // the "Pull requests" tab
  await expect(page.getByText("fix: retry Slack webhooks on 429")).toBeVisible();
  await r.move(page.getByText("fix: retry Slack webhooks on 429"), 800);
  await r.hold(1200);
  await r.stop();

  // Two workspaces, each with its own uncommitted edit.
  const { repo } = fixture();
  writeInWorkspace(repo, CACHE, "packages/api/src/cache.ts", CACHE_EDIT);
  writeInWorkspace(repo, MARKETING, "packages/web/src/lib/feed.ts", FEED_SRC);
  await r.start("isolation");
  await r.click(row(page, CACHE));
  await r.click(tab(page, "Changes"));
  await r.focus(CHANGES, 0);
  await r.hold(1400);
  await r.focus(null);
  await r.click(row(page, MARKETING));
  await expect(row(page, MARKETING, { selected: true })).toBeVisible();
  await r.click(tab(page, "Changes"));
  await r.focus(CHANGES, 0);
  await r.hold(1600);
  await r.stop();

  // Conflicts, handed to an agent as a new commit.
  await r.start("conflicts");
  const resolveButton = page.getByRole("button", { name: "Resolve conflicts…" });
  await r.click(file(page, "packages/web/src/pages/Home.tsx").first());
  await r.focus([700, 102, 700, 420]);
  await r.click(resolveButton);
  await expect(page.getByRole("button", { name: "Plan" })).toBeVisible();
  await r.move(page.getByRole("button", { name: "Plan" }), 700);
  await r.hold(1600);
  await r.focus(null);
  await r.click([1362, 171]); // the popover's close button
  await expect(page.getByRole("button", { name: "Plan" })).toHaveCount(0);
  await r.hold(300);
  await r.stop();

  // A line comment on the diff, for the agent.
  await r.start("review");
  await r.click(file(page, "packages/web/src/lib/client.ts"));
  const add = page.getByRole("button", { name: "Add comment on packages/web/src/lib/client.ts line 6", exact: true });
  const [ax, ay] = await r.point(add);
  await r.focus([ax - 110, ay - 140, 800, 440], 0);
  await r.move([ax + 260, ay], 700);
  await r.click(add, { ms: 500 });
  const input = page.getByRole("textbox", { name: "Add a comment…" });
  await expect(input).toBeVisible();
  await r.type("fall back to the raw body here");
  await r.hold(300);
  await r.click(page.getByRole("button", { name: "Add comment", exact: true }));
  await expect(input).toHaveCount(0);
  await r.hold(1400);
  await r.stop();

  // A workspace stacked on another, from the sidebar.
  await r.start("stack");
  await r.focus(SIDEBAR, 0);
  await r.click(row(page, CACHE), { button: 3 });
  await r.click(page.getByRole("menuitem", { name: "Stack on this…" }));
  const name = page.getByLabel("Workspaces", { exact: true });
  await expect(name).toBeVisible();
  await r.focus(null);
  await r.type("feat/agent-one");
  await r.click(page.getByRole("button", { name: "Create workspace" }));
  await r.focus(SIDEBAR, 0);
  await expect(row(page, /^feat\/agent-one-[0-9a-z]{6}$/)).toBeVisible();
  await r.move(row(page, /^feat\/agent-one-[0-9a-z]{6}$/), 700);
  await r.hold(1600);
  await r.stop();

  // `treq send` from the workspace shell: the thumbnail, then the lightbox.
  await row(page, MARKETING).click();
  await tab(page, "Commits").click();
  await row(page, MARKETING).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Open shell" }).click();
  await expect(page.getByText("Shell", { exact: true })).toBeVisible();
  await page.mouse.click(900, 760);
  // A short prompt, and no "Sent <temp path>" line.
  await page.keyboard.type("PS1='event-bus $ '; treq() { command treq \"$@\" >/dev/null; }; clear\n");
  await sleep(800);
  await r.start("send");
  await r.focus([280, 590, 640, 300], 0); // the prompt and where the thumbnail lands
  await r.click([700, 760], { ms: 500 }); // focus the terminal
  await r.type("treq send ~/research-draft.svg");
  await r.key("Return");
  const preview = page.getByRole("button", { name: "Open research-draft.svg" });
  await expect(preview).toBeVisible();
  await r.hold(500);
  await r.click(preview);
  await r.focus(null);
  await expect(page.getByRole("dialog", { name: "Preview" })).toBeVisible();
  await r.hold(1800);
  await r.key("Escape");
  await r.hold(400);
  await r.stop();

  // An agent started from a prompt, streaming in its terminal.
  await r.start("agent");
  await r.click(tab(page, "Code"));
  await r.click(page.getByRole("button", { name: "Start an agent", exact: true }));
  const dialog = page.getByRole("dialog", { name: "Start a new agent session" });
  await expect(dialog).toBeVisible();
  await r.focus(dialog);
  // Found before typing: a locator inside the dialog takes seconds to resolve.
  const send = await r.point(dialog.getByRole("button", { name: "Send" }));
  await r.type("Handle empty event_message in postEvent");
  await r.hold(300);
  await r.click(send);
  await expect(dialog).toHaveCount(0);
  await r.focus(AGENT_PANE, 0); // the agent's terminal, beside the shell
  await r.move([1100, 800], 900);
  await r.hold(3200);
  await r.stop();
}

mkdirSync(outDir, { recursive: true });
const app = spawn(process.execPath, [join(here, "../landing/launch.ts")], {
  cwd: resolve(here, ".."),
  stdio: "inherit",
  detached: true,
});
let failed = false;
let page: Page | undefined;
try {
  await serverUp(app, port, 180_000);
  const browser = await chromium.connect(`ws://127.0.0.1:${port}/`);
  page = await (await browser.newContext()).newPage();
  await record(page);
  console.log(`wrote the demo clips to ${outDir}`);
} catch (error) {
  failed = true;
  console.error(error);
  const failure = resolve(here, "../test-results/demo/failure.png");
  mkdirSync(dirname(failure), { recursive: true });
  await page
    ?.screenshot({ path: failure })
    .catch((shotError: unknown) => console.error("failure screenshot failed:", shotError));
} finally {
  try {
    if (app.pid) process.kill(-app.pid, "SIGTERM");
  } catch {
    // ESRCH: the process group has already exited.
  }
}
process.exit(failed ? 1 : 0);
