// Terminal text matches the UI's body text size (13px by default).
import { capture } from "./capture.ts";
import { openTab, openWorkspace, row, settle } from "./helpers.ts";
import { test } from "@playwright/test";

const BRANCH = "feat/keyvalues-cache";

test("terminal: text size matches the sidebar", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await row(page, BRANCH).getByRole("button", { name: "Open shell" }).click();
  await settle(page, 2500);
  await page.mouse.click(1000, 780);
  await page.keyboard.type("PS1='$ '; clear\n");
  await settle(page, 800);
  await page.keyboard.type(`echo ${BRANCH}\n`);
  await settle(page, 1200);
  await capture(page, {
    name: "35-terminal-font-size",
    title: "Terminal text beside the sidebar",
    expectations: [
      "The terminal's text is the same height as the sidebar's row labels",
      "Terminal lines are not clipped or overlapping",
    ],
  });
});
