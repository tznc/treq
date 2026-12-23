// The devcontainer.json kept outside every repository: the application's, in
// Settings, and a saved project's, in its instructions dialog.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, ready, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

const edit = (page: Page) =>
  page.getByRole("button", { name: "Edit devcontainer.json", exact: true });

/** The devcontainer.json created under the app data directory's `folder`. */
function created(folder: string): string {
  const root = readdirSync(tmpdir())
    .filter((d) => d.startsWith("treq-qa-"))
    .map((d) => join(tmpdir(), d))
    .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
  if (!root) throw new Error("no QA fixture");
  const file = readdirSync(root, { recursive: true, encoding: "utf8" }).find(
    (f) => f.endsWith("devcontainer.json") && f.includes(`/${folder}/`),
  );
  if (!file) throw new Error(`no ${folder} devcontainer.json under ${root}`);
  return join(root, file);
}

test("devcontainer: application config", async ({ page }) => {
  await ready(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("tab", { name: "Application" }).click();
  await page.mouse.move(950, 500);
  await page.mouse.wheel(0, 6000);
  await settle(page, 1200);
  await expect(edit(page)).toBeVisible();
  await capture(page, {
    name: "52-devcontainer-01-application",
    title: "Settings: application devcontainer",
    expectations: [
      "A 'Devcontainer' block sits last, below Agent instructions",
      "It has an 'Edit devcontainer.json' button and one line of help text",
    ],
  });
  await edit(page).click();
  await settle(page, 1500);
  expect(readFileSync(created("devcontainer"), "utf8")).toContain('"image"');
  await page.getByRole("button", { name: "Back", exact: true }).click();
});

test("devcontainer: project config", async ({ page }) => {
  await home(page);
  const project = page.getByRole("button", { name: /^Project: / });
  await project.click();
  await page.getByRole("menuitem", { name: "Save Project…" }).click();
  await settle(page, 1000);
  await page.keyboard.press("Enter");
  await settle(page, 6000);
  await project.click();
  await page.getByRole("menuitem", { name: "Project Instructions…" }).click();
  await settle(page, 1200);
  await expect(edit(page)).toBeVisible();
  await capture(page, {
    name: "52-devcontainer-02-project",
    title: "Project instructions: devcontainer",
    expectations: [
      "A 'Devcontainer' row sits below the context files, with its button aligned to 'Add files…'",
      "Its help text names the project's repositories without a devcontainer.json",
    ],
  });
  await edit(page).click();
  await settle(page, 1500);
  const config = created("projects");
  expect(readFileSync(config, "utf8")).toContain('"image"');
  await expect(page.getByRole("dialog")).toBeVisible();
});
