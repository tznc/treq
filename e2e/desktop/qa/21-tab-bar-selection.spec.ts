// The tab bar selects the tab whose body shows, including the frames right
// after switching to a workspace that hasn't been opened yet.
import { expect, test } from "@playwright/test";
import { CACHE, MARKETING } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, row, settle } from "./helpers.ts";

test("tab-bar-selection: switching to an unopened workspace from Changes", async ({ page }) => {
  await openWorkspace(page, MARKETING);
  await openTab(page, "Changes");
  await settle(page);
  await capture(page, {
    name: "tab-bar-selection-01-changes-before-switch",
    expectations: ["The Changes tab is selected and the body shows the Changes view."],
  });
  await row(page, CACHE).click();
  // Right after the click, before the new workspace's header has read.
  await capture(page, {
    name: "tab-bar-selection-02-first-frame-after-switch",
    expectations: [
      "Exactly one tab in the tab bar is selected.",
      "The selected tab names the view the body shows.",
    ],
  });
  await settle(page, 2000);
  await expect(page.getByRole("tab", { selected: true })).toHaveCount(1);
  await capture(page, {
    name: "tab-bar-selection-03-after-load",
    expectations: [
      "Exactly one tab in the tab bar is selected.",
      "The selected tab names the view the body shows.",
    ],
  });
});
