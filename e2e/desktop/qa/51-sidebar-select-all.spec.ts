// Cmd+A (Ctrl+A) in the sidebar: a press on a row focuses the sidebar; the
// first Cmd+A selects that row's stack, the second the whole repository, the
// third every repository's workspaces. A row outside a stack selects the
// repository at once.
import { expect, type Page, test } from "@playwright/test";
import { ALERTING, CACHE, MARKETING, STACK_PARENT } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { mod, openWorkspace, ready, row, settle, title } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

const STACK = [STACK_PARENT, MARKETING];
const ALL = [STACK_PARENT, MARKETING, CACHE, ALERTING];
/** The seeded supporting repository's one workspace. */
const DOCS = "docs/getting-started";

function selected(page: Page, name: string) {
  return page.getByRole("button", { name: title(name), exact: true, selected: true }).first();
}

async function selectAll(page: Page): Promise<void> {
  await page.keyboard.press(`${mod}+a`);
  await settle(page, 600);
}

test("sidebar-select-all: grows from the stack to the repository", async ({ page }) => {
  await ready(page);
  await openWorkspace(page, MARKETING);
  await row(page, MARKETING).click();
  await selectAll(page);
  for (const name of STACK) await expect(selected(page, name)).toBeVisible();
  for (const name of [CACHE, ALERTING]) await expect(selected(page, name)).toHaveCount(0);
  await capture(page, {
    name: "51-sidebar-select-all-01-stack",
    title: "First Ctrl+A: the open workspace's stack",
    expectations: [
      "feat/event-ingest and the workspace stacked on it are both highlighted",
      "feat/keyvalues-cache and feat/alerting-logs are not highlighted",
    ],
  });
  await selectAll(page);
  for (const name of ALL) await expect(selected(page, name)).toBeVisible();
  await expect(selected(page, DOCS)).toHaveCount(0);
  await capture(page, {
    name: "51-sidebar-select-all-02-repository",
    title: "Second Ctrl+A: every workspace in the repository",
    expectations: [
      "Every lorem-ipsum/event-bus workspace row is highlighted",
      "docs-site's docs/getting-started row is not highlighted",
    ],
  });
  await selectAll(page);
  for (const name of [...ALL, DOCS]) await expect(selected(page, name)).toBeVisible();
  await capture(page, {
    name: "51-sidebar-select-all-04-every-repository",
    title: "Third Ctrl+A: every workspace in every repository",
    expectations: ["Every workspace row of both repositories, docs-site's included, is highlighted"],
  });
});

test("sidebar-select-all: a row outside a stack selects the repository", async ({ page }) => {
  await ready(page);
  await openWorkspace(page, CACHE);
  await row(page, CACHE).click();
  await selectAll(page);
  for (const name of ALL) await expect(selected(page, name)).toBeVisible();
  await capture(page, {
    name: "51-sidebar-select-all-03-unstacked",
    title: "Ctrl+A on an unstacked workspace: the whole repository",
    expectations: ["Every workspace row in the sidebar is highlighted"],
  });
});
