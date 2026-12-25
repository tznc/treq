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
      "A 'Devcontainer' path field sits last, below Agent instructions",
      "A red line under it says it couldn't save because /gone/devcontainer.json does not exist",
    ],
  });
  await field(page).fill(path);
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
  await field(page).fill(path);
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await open();
  await expect(field(page)).toHaveValue(path);
  await capture(page, {
    name: "52-devcontainer-02-project",
    title: "Project instructions: devcontainer path",
    expectations: [
      "A 'Devcontainer' field below the context files holds the path into the configs repository",
      "Its help text names the project's repositories without a devcontainer.json",
    ],
  });
  await page.keyboard.press("Escape");
  const status = execFileSync("git", ["-C", fixture().repo, "status", "--porcelain"], { encoding: "utf8" });
  expect(status).toBe("");
});
