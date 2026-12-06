// Captures the landing page screenshots from the running app on the demo
// repository (`seed.ts`) and writes each PNG named in
// web/src/data/landing-screenshots.json into web/static/img/landing/ (or
// `LANDING_OUT`). A plain script, not a test (`npm run landing`): it starts
// the app with `launch.ts`, runs the steps in order on one window, and exits
// non-zero on the first failed step, after saving a screenshot of it.
//
// A few targets (a diff line's comment button, a thread's toggle, the
// GitHub tabs) are not observable elements,
// so those steps click a fixed point. The window is a fixed 1400x900 and the
// seed is deterministic, so the points hold; each step then waits on an
// observable result, so a moved target fails the run instead of capturing
// the wrong state.
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, expect as baseExpect, type Page } from "@playwright/test";
import { port } from "../env.ts";
import { agentCalls, fixture } from "../fixture.ts";
import {
  CACHE,
  CACHE_EDIT,
  FEED_SRC,
  MARKETING,
  writeInWorkspace,
} from "./seed.ts";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "../../..");
const outDir = resolve(
  process.env.LANDING_OUT ?? join(repoRoot, "web/static/img/landing"),
);
const expected: string[] = JSON.parse(
  readFileSync(join(repoRoot, "web/src/data/landing-screenshots.json"), "utf8"),
);
const written = new Set<string>();
const expect = baseExpect.configure({ timeout: 15_000 });

// Per-step timing, so a slow CI run shows which step took the time.
const started = Date.now();
let last = started;
function mark(step: string): void {
  const now = Date.now();
  const s = (ms: number) => (ms / 1000).toFixed(1);
  console.log(`[landing] +${s(now - last)}s (total ${s(now - started)}s) ${step}`);
  last = now;
}

type Clip = { x: number; y: number; width: number; height: number };

// Regions of the 1400x900 window.
const SIDEBAR: Clip = { x: 0, y: 0, width: 280, height: 900 };
const MAIN: Clip = { x: 280, y: 0, width: 1120, height: 900 };
/** The Changes tab: its file list and the diff, below the tab bar. */
const CHANGES: Clip = { x: 280, y: 102, width: 1120, height: 759 };

/**
 * Moves the pointer to the empty foot of the sidebar, off every control and
 * list row. A hover tooltip only closes when the pointer travels away from
 * its target, so the move takes steps.
 */
async function rest(page: Page): Promise<void> {
  await page.mouse.move(140, 880, { steps: 12 });
}

async function shot(page: Page, name: string, clip?: Clip): Promise<void> {
  expect(expected, `${name} is not in landing-screenshots.json`).toContain(
    name,
  );
  await rest(page);
  await page.screenshot({ path: join(outDir, name), ...(clip ? { clip } : {}) });
  written.add(name);
  mark(name);
}

/** The shell pane under the tabs, where `treq send` shows its thumbnail. */
const SHELL: Clip = { x: 280, y: 603, width: 1120, height: 297 };

/**
 * Retries screenshots of `clip` until it differs from `before` (when given)
 * and two frames in a row match: for state the app draws but does not expose
 * as an element, such as terminal output.
 */
async function settle(page: Page, clip?: Clip, before?: Buffer): Promise<void> {
  let last: Buffer | undefined;
  await expect(async () => {
    const now = await page.screenshot(clip ? { clip } : {});
    const prev = last;
    last = now;
    if (before) expect(now.equals(before), "still unchanged").toBe(false);
    expect(prev?.equals(now), "still changing").toBe(true);
  }).toPass({ intervals: [50], timeout: 20_000 });
}

/** Retries until the fake `gh` has answered a call whose arguments contain `text`. */
async function ghAnswered(text: string): Promise<void> {
  const exits = join(fixture().root, "gh-exits.log");
  await expect(() => {
    expect(readFileSync(exits, "utf8")).toContain(text);
  }).toPass({ intervals: [50], timeout: 20_000 });
}

/** The Code tab's agent prompt dialog. */
function promptDialog(page: Page) {
  return page.getByRole("dialog", { name: "Start a new agent session" });
}

/** A file's row in the Changes list. */
function file(page: Page, path: string) {
  return page.getByRole("button", { name: path, exact: true });
}

// The fake `gh` PR titles; untitled workspaces take them on the first PR poll.
const PR_TITLES: Record<string, string> = {
  [MARKETING]: "feat: handle empty event messages",
  [CACHE]: "feat: keyvalues cache",
};

/** A workspace's sidebar row: its branch until the PR poll, then its PR title. */
function row(
  page: Page,
  branch: string | RegExp,
  options: { selected?: boolean } = {},
) {
  const byBranch = page.getByRole("button", { name: branch, exact: true, ...options });
  const title = typeof branch === "string" ? PR_TITLES[branch] : undefined;
  if (!title) return byBranch;
  // A commit can share the PR title; only a workspace row has "Start agent".
  const byTitle = page
    .getByRole("button", { name: title, exact: true, ...options })
    .filter({ has: page.getByRole("button", { name: "Start agent" }) });
  return byBranch.or(byTitle);
}

/** `branch` with the random suffix a new branch gets. */
function suffixed(branch: string): RegExp {
  return new RegExp(`^${branch}-[0-9a-z]{6}$`);
}

async function openWorkspace(
  page: Page,
  branch: string | RegExp,
): Promise<void> {
  await row(page, branch).click();
  await expect(row(page, branch, { selected: true })).toBeVisible();
}

async function openTab(page: Page, name: string): Promise<void> {
  await page.getByRole("tab", { name }).click();
  await expect(page.getByRole("tab", { name, selected: true })).toBeVisible();
  mark(`tab ${name}`);
}

/** Comments on a diff line through its gutter's add button. */
async function commentOnLine(
  page: Page,
  path: string,
  line: number,
  text: string,
): Promise<void> {
  const add = page.getByRole("button", {
    name: `Add comment on ${path} line ${line}`,
    // Without exact, "line 1" also matches "line 10" and "line 11".
    exact: true,
  });
  // The button only shows while the line is hovered, so the pointer goes there
  // first.
  const box = await add.boundingBox();
  if (!box) throw new Error(`no add comment button for ${path} line ${line}`);
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(x + 150, y);
  await page.mouse.move(x, y, { steps: 4 });
  await page.mouse.click(x, y);
  const input = page.getByRole("textbox", { name: "Add a comment…" });
  await expect(input).toBeVisible();
  await input.fill(text);
  await page.getByRole("button", { name: "Add comment", exact: true }).click();
  await expect(input).toHaveCount(0);
}

/** Types a task into the Agent dialog, captures it, then closes it. */
async function typePrompt(
  page: Page,
  name: string,
  text: string,
): Promise<void> {
  await page.getByRole("button", { name: "Start an agent", exact: true }).click();
  const dialog = promptDialog(page);
  await expect(dialog).toBeVisible();
  const box = dialog.getByRole("textbox", { name: "Describe a task…" });
  await box.fill(text);
  await expect(box).toHaveValue(text);
  const clip = await dialog.boundingBox();
  if (!clip) throw new Error("agent prompt dialog not on screen");
  await shot(page, name, clip);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
}

async function capture(page: Page): Promise<void> {
  await page.setViewportSize({ width: 1400, height: 900 });
  await expect(
    page.getByRole("button", { name: "Command palette" }),
  ).toBeVisible({
    timeout: 30_000,
  });
  await expect(row(page, MARKETING)).toBeVisible({ timeout: 30_000 });
  // The PR status poll fills the stack's PR and CI state.
  await ghAnswered("statusCheckRollup");
  await settle(page, SIDEBAR);

  // The sidebar's stacked workspaces, on the home view.
  await shot(page, "sidebar.png", SIDEBAR);

  // GitHub: issues, then pull requests (both from the fake `gh`).
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "New", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText("Empty event payloads drop the Discord body"),
  ).toBeVisible();
  await shot(page, "github-issues.png", MAIN);
  await page.mouse.click(422, 62); // the "Pull requests" tab
  await expect(page.getByText("fix: retry Slack webhooks on 429")).toBeVisible();
  await shot(page, "github.png", MAIN);

  // Prompts typed into a workspace's Agent dialog.
  await openWorkspace(page, MARKETING);
  await openTab(page, "Code");
  await typePrompt(page, "prompt.png", "create a workspace for this fix");
  await typePrompt(
    page,
    "move-changes.png",
    "Move my changes to a new workspace and continue the fix there",
  );
  await typePrompt(
    page,
    "break-workspace.png",
    "Break up this workspace into smaller stacked or separate workspaces",
  );
  await openWorkspace(page, CACHE);
  await openTab(page, "Code");
  await typePrompt(
    page,
    "spawn-before.png",
    "Split the work across 3 agents in 3 different workspaces",
  );

  // The conflicted Home.tsx, handed to an agent for a new commit.
  await openWorkspace(page, MARKETING);
  await openTab(page, "Changes");
  const resolve = page.getByRole("button", { name: "Resolve conflicts…" });
  await expect(resolve).toBeVisible();
  // Home.tsx under Conflicts (it is listed again under Committed).
  await file(page, "packages/web/src/pages/Home.tsx").first().click();
  await resolve.click();
  await expect(page.getByRole("button", { name: "Plan" })).toBeVisible();
  await shot(page, "conflict-new-commit.png", CHANGES);
  await page.mouse.click(1362, 171); // the popover's close button
  await expect(page.getByRole("button", { name: "Plan" })).toHaveCount(0);

  // A resolved GitHub thread and a local comment on client.ts.
  await file(page, "packages/web/src/lib/client.ts").click();
  await commentOnLine(page, "packages/web/src/lib/client.ts", 6, "remove this");
  await page.mouse.click(571, 474); // unfold the resolved thread
  await expect(
    page.getByText("JSON.stringify is the right fallback when event_message is empty."),
  ).toBeVisible();
  await shot(page, "review.png", CHANGES);

  // The conflicted commit, resolved in place from the Commits tab.
  await openTab(page, "Commits");
  await page.getByRole("button", { name: "Resolve conflicts…" }).click();
  const instructions = page.getByRole("textbox", {
    name: /^e\.g\. Prefer the workspace-side changes/,
  });
  await expect(instructions).toBeVisible();
  const field = await instructions.boundingBox();
  const action = await page
    .getByRole("button", { name: "Resolve", exact: true })
    .boundingBox();
  if (!field || !action) throw new Error("resolve dialog not on screen");
  await shot(page, "conflict-inplace.png", {
    x: field.x - 24,
    y: field.y - 56,
    width: field.width + 48,
    height: action.y + action.height + 24 - (field.y - 56),
  });
  await page.getByRole("button", { name: "Close" }).click();

  // Two workspaces, each with its own uncommitted edit.
  const { repo } = fixture();
  writeInWorkspace(repo, CACHE, "packages/api/src/cache.ts", CACHE_EDIT);
  writeInWorkspace(repo, MARKETING, "packages/web/src/lib/feed.ts", FEED_SRC);
  await openWorkspace(page, CACHE);
  await openTab(page, "Changes");
  await shot(page, "isolation-left.png", CHANGES);
  await openWorkspace(page, MARKETING);
  await openTab(page, "Changes");
  await shot(page, "isolation-right.png", CHANGES);

  // Review comments on an uncommitted and a committed file.
  await openWorkspace(page, CACHE);
  await openTab(page, "Changes");
  await commentOnLine(page, "packages/api/src/cache.test.ts", 4, "cover the miss path");
  await commentOnLine(page, "packages/api/src/cache.ts", 1, "keep the map private");
  await shot(page, "code-reviews.png", CHANGES);

  // Three agent workspaces stacked on the cache workspace.
  for (const name of ["one", "two", "three"]) {
    const branch = `feat/agent-${name}`;
    await row(page, CACHE).hover();
    await row(page, CACHE)
      .getByRole("button", { name: "Stack on this…" })
      .click();
    await page.getByLabel("Workspaces", { exact: true }).fill(branch);
    await page.getByRole("button", { name: "Create workspace" }).click({ timeout: 20_000 });
    // A new branch gets a random suffix: `feat/agent-one-<6 chars>`.
    await expect(row(page, suffixed(branch))).toBeVisible({ timeout: 20_000 });
    await rest(page);
  }
  await openWorkspace(page, suffixed("feat/agent-one"));
  await shot(page, "spawn-after.png", SIDEBAR);

  // `treq send` from the workspace shell: the thumbnail, then the lightbox.
  await openWorkspace(page, MARKETING);
  await openTab(page, "Commits");
  await row(page, MARKETING).hover();
  await row(page, MARKETING)
    .getByRole("button", { name: "Open shell" })
    .click();
  await expect(page.getByText("Shell", { exact: true })).toBeVisible();
  await page.mouse.click(900, 760); // focus the terminal
  // A short prompt, and no "Sent <absolute path>" line, keep the fixture's
  // temp dir out of the shot. The shell runs the two lines in order.
  await page.keyboard.type("PS1='event-bus $ '; clear\n");
  await page.keyboard.type("treq send ~/research-draft.svg >/dev/null\n");
  const preview = page.getByRole("button", { name: "Open research-draft.svg" });
  await expect(preview).toBeVisible();
  await shot(page, "send-thumb.png", SHELL);
  const lightbox = page.getByRole("dialog", { name: "Preview" });
  await preview.click();
  await expect(lightbox).toBeVisible();
  await shot(page, "send-lightbox.png");
  await page.keyboard.press("Escape");
  await expect(lightbox).toHaveCount(0);

  // The Commits tab with a commit open and an agent in the terminal pane.
  await row(page, MARKETING).hover();
  const starts = agentCalls().length;
  await row(page, MARKETING)
    .getByRole("button", { name: "Start agent" })
    .click();
  await expect.poll(() => agentCalls().length, { intervals: [50] }).toBeGreaterThan(starts);
  // The row spins while the agent streams, then shows its conflict dot again.
  await expect(row(page, MARKETING).getByRole("img", { name: "Conflict" })).toBeVisible();
  await page.mouse.click(330, 346); // unfold "feat: handle empty event messages"
  await shot(page, "commits.png");

  // Every PNG the site lists came from this run.
  expect([...written].sort()).toEqual([...expected].sort());
}

/** Resolves once gpui-playwright accepts connections on `port`. */
async function waitForApp(app: ReturnType<typeof spawn>): Promise<void> {
  const deadline = Date.now() + 180_000;
  for (;;) {
    if (app.exitCode !== null) throw new Error(`launch.ts exited (${app.exitCode})`);
    try {
      await fetch(`http://127.0.0.1:${port}/`);
      return;
    } catch {
      if (Date.now() > deadline) throw new Error("the app did not start in 3 minutes");
      await new Promise((r) => setTimeout(r, 500));
    }
  }
}

mkdirSync(outDir, { recursive: true });
const app = spawn(process.execPath, [join(here, "launch.ts")], {
  cwd: resolve(here, ".."),
  stdio: "inherit",
  detached: true,
});
let page: Page | undefined;
let failed = false;
try {
  await waitForApp(app);
  mark("app ready");
  const browser = await chromium.connect(`ws://127.0.0.1:${port}/`);
  page = await (await browser.newContext()).newPage();
  mark("connected");
  await capture(page);
  console.log(`wrote ${written.size} screenshots to ${outDir}`);
} catch (error) {
  failed = true;
  console.error(error);
  const failure = resolve(here, "../test-results/landing/failure.png");
  mkdirSync(dirname(failure), { recursive: true });
  await page?.screenshot({ path: failure }).catch((shotError: unknown) => console.error("failure screenshot failed:", shotError));
} finally {
  // launch.ts and the app share the detached process group.
  try {
    process.kill(-app.pid!, "SIGTERM");
  } catch {
    // ESRCH: the process group has already exited.
  }
}
process.exit(failed ? 1 : 0);
