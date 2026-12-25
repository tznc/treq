// Chaos on the devcontainer that lives outside the work repositories: a
// private configs repository holds the files and Treq stores their paths. A
// fake `devcontainer` and `docker` stand in for the real ones and keep one
// flag file per running container, so the runs are fast and every call is
// logged. First the use case and its races (the file moved, edited or broken
// behind the app, double clicks, a failing CLI), then a seeded monkey over
// settings, the project dialog, the environment pickers and terminals. After
// each step the app must be alive and answering with no `panicked` in its
// log, and the work repository must stay clean. `QA_SEED` and `CHAOS_STEPS`
// vary the monkey; the seed and the trail print.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { writeBin } from "../harness.ts";
import { capture } from "./capture.ts";
import { focusMain, home, noteMiss, ready, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

const STEPS = Number(process.env.CHAOS_STEPS ?? 60);
const seed0 = Number(process.env.QA_SEED ?? 5301);
let seed = seed0;
const trail: string[] = [];
const note = (what: string) => trail.push(what);

function random(): number {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = seed;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
}
const pick = <T>(items: T[]): T => {
  const item = items[Math.floor(random() * items.length)];
  if (item === undefined) throw new Error("pick from an empty list");
  return item;
};

const { root, repo } = fixture();
const bin = join(root, "bin");
const calls = join(root, "devcontainer-calls.log");
const running = join(root, "container-running");
const failing = join(root, "devcontainer-fails");
const appConfig = join(root, "configs", "app", "devcontainer.json");
const projectConfig = join(root, "configs", "prøject dir", "devcontainer.json");

function write(path: string, text = '{"image":"alpine:3.20"}\n') {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}
const log = () => (existsSync(calls) ? readFileSync(calls, "utf8") : "");
const count = (what: string) => log().split("\n").filter((l) => l.startsWith(what)).length;

const field = (page: Page) => page.getByRole("textbox", { name: "Path to a devcontainer.json" });
const environment = (page: Page) => page.getByRole("button", { name: /^(Local|Devcontainer)$/ });

/** Alive, answering, not panicked; the work repository clean. */
async function alive(page: Page): Promise<void> {
  const what = `after ${trail.at(-1) ?? "start"} (seed ${seed0})\n${trail.join("\n")}`;
  await expect(page.getByRole("button", { name: "Command palette" }), `no answer ${what}`)
    .toBeVisible({ timeout: 20_000 });
  const app = readFileSync(join(root, "app.log"), "utf8");
  const at = app.indexOf("panicked");
  expect(at, `panic ${what}\n${app.slice(Math.max(0, at - 400), at + 600)}`).toBe(-1);
  const status = execFileSync("git", ["-C", repo, "status", "--porcelain"], { encoding: "utf8" });
  expect(status, `work repo dirty ${what}`).toBe("");
}

async function escAll(page: Page) {
  for (let i = 0; i < 3; i++) await page.keyboard.press("Escape");
  await settle(page, 300);
}

async function shot(page: Page, name: string, title: string, expectations: string[]) {
  await capture(page, { name: `53-devcontainer-chaos-${name}`, title, expectations, rest: false, screen: true });
}

async function setApplicationPath(page: Page, path: string) {
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("tab", { name: "Application" }).click();
  await page.mouse.move(950, 500);
  await page.mouse.wheel(0, 6000);
  await settle(page, 800);
  await field(page).fill(path);
  // Leaves inside the save's debounce: the edit must still be saved.
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await settle(page, 1000);
}

/** Opens the task composer on the work repository. */
async function composer(page: Page) {
  await escAll(page);
  await page.getByRole("button", { name: "Start an agent" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await settle(page, 1200);
}

const environmentPicker = (page: Page, name: string | RegExp) =>
  page.getByRole("dialog").getByRole("button", { name });

async function openEnvironment(page: Page) {
  await environmentPicker(page, /^(Local|Devcontainer)$/).click();
  await settle(page, 500);
}

test.beforeAll(() => {
  writeBin(
    bin,
    "devcontainer",
    `#!/bin/sh
echo "$1 $*" >> '${calls}'
config=
while [ $# -gt 0 ]; do
  case "$1" in up|exec) cmd=$1 ;; --config) config=$2 ;; sh) break ;; esac
  shift
done
if [ -n "$config" ] && [ ! -f "$config" ]; then echo "no $config" >&2; exit 1; fi
if [ "$cmd" = up ]; then
  sleep 1
  if [ -f '${failing}' ]; then echo '{"outcome":"error","message":"image not found"}'; exit 1; fi
  touch '${running}'
  echo '{"outcome":"success","containerId":"c1","remoteUser":"dev"}'
  exit 0
fi
[ -f '${running}' ] || { echo "Dev container not found." >&2; exit 1; }
export IN_CONTAINER=1
exec "$@"
`,
  );
  writeBin(
    bin,
    "docker",
    `#!/bin/sh
if [ "$1" = ps ] && [ -f '${running}' ]; then echo c1; fi
exit 0
`,
  );
  console.log(`[devcontainer-chaos] seed=${seed0} root=${root}`);
});

test.afterAll(() => {
  console.log(`[devcontainer-chaos] seed=${seed0} trail:\n${trail.join("\n")}`);
});

test("devcontainer-chaos: targeted scenarios", async ({ page }) => {
  test.setTimeout(600_000);
  await ready(page);
  write(appConfig);
  write(projectConfig);

  note("leave Settings within the debounce");
  await setApplicationPath(page, appConfig);
  await alive(page);

  note("the first agent starts the container, with nothing picked");
  await composer(page);
  await expect(environmentPicker(page, "Devcontainer")).toBeVisible();
  await page.keyboard.type("hello container");
  await page.getByRole("button", { name: "Send" }).click();
  await expect.poll(() => count("up")).toBe(1);
  await shot(page, "01-starting", "The first agent while its container starts", [
    "The agent's pane says it is starting; it is not blank",
  ]);
  await expect.poll(() => count("exec"), { timeout: 20_000 }).toBe(1);
  expect(count("up")).toBe(1);
  expect(log()).toContain(`--config ${appConfig}`);
  await settle(page, 3000);
  await shot(page, "02-agent", "The agent in the application's devcontainer", [
    "The agent's output shows and the environment reads Devcontainer with a green dot",
  ]);
  await alive(page);

  note("the container stops behind the app, then two agents at once");
  rmSync(running);
  for (const task of ["second agent", "third agent"]) {
    await composer(page);
    await page.keyboard.type(task);
    await page.getByRole("button", { name: "Send" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  }
  await expect.poll(() => count("exec"), { timeout: 20_000 }).toBe(3);
  expect(count("up"), "one start for two agents").toBe(2);
  await settle(page, 3000);
  await shot(page, "03-restarted", "Two agents after the container was stopped", [
    "All three agents show output; none is blank",
  ]);
  await alive(page);

  note("project path wins over the application's");
  await escAll(page);
  await home(page);
  const project = page.getByRole("button", { name: /^Project: / });
  await project.click();
  await page.getByRole("menuitem", { name: "Save Project…" }).click();
  await settle(page, 1000);
  await page.keyboard.press("Enter");
  await settle(page, 5000);
  await project.click();
  await page.getByRole("menuitem", { name: "Project Instructions…" }).click();
  await settle(page, 1000);
  await field(page).fill(projectConfig);
  await page.getByRole("button", { name: "Save", exact: true }).dblclick();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  rmSync(running);
  await composer(page);
  await openEnvironment(page);
  await page.getByRole("menuitem", { name: "Start devcontainer" }).dblclick();
  await expect.poll(() => log()).toContain(`--config ${projectConfig}`);
  await settle(page, 2000);
  await alive(page);

  note("the project's file moves away: no silent switch to the application's");
  rmSync(running);
  renameSync(projectConfig, `${projectConfig}.moved`);
  await composer(page);
  await openEnvironment(page);
  await shot(page, "04-missing", "The project's devcontainer.json is gone", [
    "The Devcontainer row is disabled and names the missing path",
    "The path is readable and nothing overflows the menu",
  ]);
  await expect(page.getByRole("menuitem", { name: "Start devcontainer" })).toHaveCount(0);
  await escAll(page);

  note("a broken instructions save with the stale path left alone");
  await project.click();
  await page.getByRole("menuitem", { name: "Project Instructions…" }).click();
  await settle(page, 1000);
  await page.keyboard.type("Use pnpm.");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("dialog"), "a stale path does not block Save").toHaveCount(0);
  renameSync(`${projectConfig}.moved`, projectConfig);
  await alive(page);

  note("the CLI fails to start the container");
  writeFileSync(failing, "");
  await composer(page);
  await openEnvironment(page);
  await page.getByRole("menuitem", { name: "Start devcontainer" }).click();
  await settle(page, 2500);
  await page.keyboard.type("fourth agent");
  await page.getByRole("button", { name: "Send" }).click();
  await settle(page, 3000);
  // The newest column is past the pane's right edge.
  await page.mouse.move(900, 750);
  await page.mouse.wheel(4000, 0);
  await settle(page, 500);
  await shot(page, "05-failure", "devcontainer up fails", [
    "A toast says the devcontainer did not start: image not found",
    "The agent's pane gives the same reason, not a blank terminal",
  ]);
  rmSync(failing);
  await escAll(page);
  await alive(page);

  note("the repository gets its own config");
  write(join(repo, ".devcontainer", "devcontainer.json"));
  await composer(page);
  await expect(environmentPicker(page, "Local"), "its own config waits to be picked").toBeVisible();
  const before = log().length;
  await openEnvironment(page);
  await page.getByRole("menuitem", { name: /^Devcontainer/ }).click();
  await expect.poll(() => log().slice(before)).toContain("up ");
  expect(log().slice(before)).not.toContain("--config");
  rmSync(join(repo, ".devcontainer"), { recursive: true });
  await settle(page, 2000);
  await escAll(page);
  await alive(page);
});

async function step(page: Page): Promise<string> {
  const kind = pick(["path", "path", "file", "file", "environment", "environment", "keys", "terminal", "container", "zoom", "resize"]);
  const miss = noteMiss(note, kind);
  switch (kind) {
    case "path": {
      const path = pick(["", appConfig, projectConfig, "~/", "~", "/", root, "devcontainer.json", "x".repeat(400), "名前 ✨/devcontainer.json"]);
      if (random() < 0.5) {
        await escAll(page);
        const settings = page.getByRole("button", { name: "Settings", exact: true });
        await settings.click({ timeout: 3000 }).catch(miss);
        await page.getByRole("tab", { name: "Application" }).click({ timeout: 3000 }).catch(miss);
        await page.mouse.wheel(0, 6000);
      } else {
        await page.getByRole("button", { name: /^Project: / }).click({ timeout: 3000 }).catch(miss);
        await page.getByRole("menuitem", { name: "Project Instructions…" }).click({ timeout: 3000 }).catch(miss);
      }
      await field(page).first().fill(path, { timeout: 3000 }).catch(miss);
      const then = pick(["Enter", "Escape", "Save", "Back"]);
      if (then === "Save" || then === "Back") {
        await page.getByRole("button", { name: then, exact: true }).first().click({ timeout: 2000 }).catch(miss);
      } else await page.keyboard.press(then);
      return `path ${JSON.stringify(path.slice(0, 40))} then ${then}`;
    }
    case "file": {
      const path = pick([appConfig, projectConfig]);
      const to = pick(["write", "empty", "broken", "gone", "folder"]);
      rmSync(path, { recursive: true, force: true });
      if (to === "write") write(path);
      if (to === "empty") write(path, "");
      if (to === "broken") write(path, "{ // not json");
      if (to === "folder") mkdirSync(path, { recursive: true });
      return `file ${path.slice(root.length)} ${to}`;
    }
    case "environment": {
      const back = page.getByRole("button", { name: "Back", exact: true });
      if (await back.count()) await back.first().click({ timeout: 2000 }).catch(miss);
      const start = page.getByRole("button", { name: "Start an agent" });
      if (random() < 0.6) await start.click({ timeout: 2000 }).catch(miss);
      await environment(page).first().click({ timeout: 3000 }).catch(miss);
      const item = pick([/^Local/, /^Devcontainer/, /^Start devcontainer/]);
      await page.getByRole("menuitem", { name: item }).first().click({ timeout: 1500 }).catch(miss);
      return `environment ${item}`;
    }
    case "terminal": {
      const key = pick(["Control+j", "Control+i", "Control+\\"]);
      await page.keyboard.press(key);
      if (key === "Control+i") {
        await page.keyboard.type("chaos");
        await page.keyboard.press(pick(["Enter", "Escape"]));
      }
      return `terminal ${key}`;
    }
    case "container": {
      const to = pick(["stop", "fail", "work"]);
      if (to === "stop") rmSync(running, { force: true });
      if (to === "fail") writeFileSync(failing, "");
      if (to === "work") rmSync(failing, { force: true });
      return `container ${to}`;
    }
    case "keys": {
      const key = pick(["Escape", "Tab", "Enter", "Shift+Tab", "Control+k", "Control+z"]);
      await page.keyboard.press(key);
      return `key ${key}`;
    }
    case "zoom": {
      const key = pick(["Control+=", "Control+-", "Control+0"]);
      await page.keyboard.press(key);
      return `zoom ${key}`;
    }
    default: {
      const size = pick([{ width: 320, height: 240 }, { width: 1900, height: 1180 }, { width: 1400, height: 900 }]);
      await page.setViewportSize(size);
      return `resize ${size.width}x${size.height}`;
    }
  }
}

test("devcontainer-chaos: seeded monkey", async ({ page }) => {
  test.setTimeout(3_600_000);
  await ready(page);
  await settle(page, 1000);
  for (let i = 0; i < STEPS; i++) {
    note(`#${i} ${await step(page)}`);
    console.log(`[devcontainer-chaos] ${new Date().toISOString()} ${trail.at(-1)}`);
    await alive(page);
  }
  await page.keyboard.press("Control+0");
  await page.setViewportSize({ width: 1400, height: 900 });
  await escAll(page);
  focusMain();
  await alive(page);
});
