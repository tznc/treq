// The devcontainer.json used by repositories without their own: Treq stores
// its path, the application's in Settings and a saved project's in its
// instructions dialog. The files sit in a repository of their own.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { home, ready, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

const field = (page: Page) => page.getByRole("textbox", { name: "Path to a devcontainer.json" });

/** Writes `<name>/devcontainer.json` in the private configs repository. */
function config(name: string): string {
  const path = join(fixture().root, "configs", name, "devcontainer.json");
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, '{"image":"alpine:3.20"}\n');
  return path;
}

/** Picks `path` in the native file dialog that "Choose file…" opens. */
async function choose(page: Page, path: string) {
  await page.getByRole("button", { name: "Choose file…" }).click();
  const title = "Choose a devcontainer.json";
  execFileSync("timeout", ["20", "xdotool", "search", "--sync", "--onlyvisible", "--name", title, "windowfocus"]);
  await settle(page, 1000);
  // "/" opens the dialog's location box, which drops keys while it opens.
  execFileSync("xdotool", ["key", "slash"]);
  await settle(page, 700);
  execFileSync("xdotool", ["type", "--delay", "20", path.slice(1)]);
  await settle(page, 500);
  await capture(page, {
    name: "52-devcontainer-03-choose-file",
    title: "The native file dialog",
    screen: true,
    expectations: ["The system file dialog is titled 'Choose a devcontainer.json' and holds the typed path"],
  });
  execFileSync("xdotool", ["key", "Return"]);
}

test("devcontainer: application path", async ({ page }) => {
  const path = config("application");
  await ready(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("tab", { name: "Application" }).click();
  await page.mouse.move(950, 500);
  await page.mouse.wheel(0, 6000);
  await settle(page, 1200);
  await field(page).fill("/gone/devcontainer.json");
  await expect(page.getByRole("alert", { name: "Couldn't save: /gone/devcontainer.json does not exist" })).toBeVisible();
  await capture(page, {
    name: "52-devcontainer-01-application-missing",
    title: "Settings: a devcontainer path that is not there",
    expectations: [
      "A 'Devcontainer (this computer only)' path field with 'Choose file…' beside it sits last",
      "A red line under it says it couldn't save because /gone/devcontainer.json does not exist",
    ],
  });
  await choose(page, path);
  await expect(field(page)).toHaveValue(path);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await settle(page, 700);
  await page.getByRole("button", { name: "Back", exact: true }).click();
});

test("devcontainer: project path", async ({ page }) => {
  const path = config("project");
  await home(page);
  const project = page.getByRole("button", { name: /^Project: / });
  await project.click();
  await page.getByRole("menuitem", { name: "Save Project…" }).click();
  await settle(page, 1000);
  await page.keyboard.press("Enter");
  await settle(page, 6000);
  const open = async () => {
    await project.click();
    await page.getByRole("menuitem", { name: "Project Instructions…" }).click();
    await settle(page, 1200);
  };
  await open();
  await choose(page, path);
  await expect(field(page)).toHaveValue(path);
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await open();
  await expect(field(page)).toHaveValue(path);
  await capture(page, {
    name: "52-devcontainer-02-project",
    title: "Project instructions: devcontainer path",
    expectations: [
      "A 'Devcontainer (this computer only)' field below the context files, with 'Choose file…', holds the path into the configs repository",
      "Its help text says it is not shared with the team",
    ],
  });
  await page.keyboard.press("Escape");
  const status = execFileSync("git", ["-C", fixture().repo, "status", "--porcelain"], { encoding: "utf8" });
  expect(status).toBe("");
});
