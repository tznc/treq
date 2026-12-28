// The devcontainer.json used by repositories without their own: Treq stores
// its path, set in Settings. The file sits in a repository of its own.
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { ready, settle } from "./helpers.ts";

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
