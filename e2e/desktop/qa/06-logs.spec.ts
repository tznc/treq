// The Logs tab: its empty state (the demo repo has no check runs), the
// source and level filters, a typed query and the Logs Explorer view.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, openTab, openWorkspace, popupBox, settle, xPointer } from "./helpers.ts";

test("logs: empty state, filters, query and explorer", async ({ page }) => {
  await openWorkspace(page, "feat/keyvalues-cache");
  await openTab(page, "Logs");
  await capture(page, {
    name: "06-logs-empty",
    title: "Logs tab: no check logs yet",
    expectations: [
      "Checks source picker, All Levels filter and search field aligned in one row",
      "Empty-state text tells how to populate the table",
      "Browse / Logs Explorer toggle alone in the row above the filters",
    ],
  });
  await page.getByRole("combobox", { name: "Log source: Checks" }).click();
  await settle(page, 900);
  await capture(page, {
    name: "06-logs-source-menu",
    title: "Logs: source picker open",
    screen: true,
    rest: false,
    expectations: ["Sources (Checks, …) listed under the trigger; the current one marked"],
  });
  await page.keyboard.press("Escape");
  await settle(page, 400);
  await page.getByRole("button", { name: "All Levels" }).click();
  await settle(page, 900);
  await capture(page, {
    name: "06-logs-level-menu",
    title: "Logs: level filter open",
    screen: true,
    rest: false,
    expectations: ["Levels listed and aligned, including a way back to All Levels"],
  });
  await page.keyboard.press("Escape");
  await settle(page, 400);

  const search = page.getByRole("textbox", { name: "Search all runs…" });
  await search.fill("level:error timeout");
  await settle(page, 1200);
  await capture(page, {
    name: "06-logs-query",
    title: "Logs: a typed query",
    expectations: ["Query text visible; table shows a no-match state, not a spinner"],
  });
  await search.fill("");

  await page.getByRole("button", { name: "Logs explorer" }).click();
  await settle(page, 1500);
  await capture(page, {
    name: "06-logs-explorer",
    title: "Logs Explorer view",
    expectations: [
      "Explorer layout (query editor, results) renders without overlap",
      "Log source picker leads the Templates row",
      "Explorer segment selected in the toggle",
    ],
  });
  const templates = page.getByRole("button", { name: "Templates" });
  if ((await templates.count()) > 0) {
    await templates.click();
    await settle(page, 900);
    await capture(page, {
      name: "06-logs-explorer-templates",
      title: "Logs Explorer: query templates menu",
      screen: true,
      rest: false,
      expectations: ["Template names readable and aligned with the trigger"],
    });
    await page.keyboard.press("Escape");
    await settle(page, 400);
  }
  const run = page.getByRole("button", { name: "Run query" });
  if ((await run.count()) > 0) {
    await run.click();
    await settle(page, 2000);
    await capture(page, {
      name: "06-logs-explorer-results",
      title: "Logs Explorer: query run on an empty logs view",
      expectations: ["An empty result table or a clear 'no rows' message, no error"],
    });
  }
  await page.getByRole("button", { name: "Browse" }).click();
  await settle(page, 600);
});

test("logs: System source has no top bar", async ({ page }) => {
  await openWorkspace(page, "feat/keyvalues-cache");
  await openTab(page, "Logs");
  await page.getByRole("combobox", { name: "Log source: Checks" }).click();
  await settle(page, 900);
  // A native menu: Checks, Agent, Reviews, App setup, System.
  focusMain();
  const menu = popupBox();
  if (!menu) throw new Error("no source menu");
  await xPointer(page, menu.x + menu.w / 2, menu.y + (menu.h * 4.5) / 5, 1);
  await settle(page, 1200);
  await expect(page.getByRole("combobox", { name: "Log source: System" })).toBeVisible();
  await capture(page, {
    name: "06-logs-system",
    title: "Logs: System source",
    expectations: [
      "System source picker, All Levels filter, Open log folder and search in one row",
      "No empty bar above the filter row",
    ],
  });
});
