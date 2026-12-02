// Bulk Archive with the open workspace among the rows: the sidebar selects
// its stack parent, and the workspace view follows it.
// Runs last: it archives two workspaces for the rest of the run.
import { expect, test } from "@playwright/test";
import { CACHE, MARKETING, STACK_PARENT } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { focusMain, openTab, openWorkspace, row, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

test("bulk archive: the view leaves the archived open workspace", async ({ page }) => {
  await openWorkspace(page, MARKETING);
  await openTab(page, "Code");
  await settle(page, 1500);
  await row(page, CACHE).click({ modifiers: ["Control"] });
  await settle(page, 800);
  focusMain();
  await page.keyboard.press("Backspace");
  await settle(page, 4000);
  await expect(row(page, MARKETING)).toHaveCount(0);
  await expect(row(page, CACHE)).toHaveCount(0);
  await capture(page, {
    name: "99-bulk-archive-open-after",
    title: "After Bulk Archive with the open workspace selected",
    expectations: [
      `${MARKETING} and ${CACHE} are gone from the sidebar, ${STACK_PARENT} is highlighted`,
      `The workspace header and Code tab show ${STACK_PARENT}, not ${MARKETING}`,
    ],
  });
  await expect(page.getByText(MARKETING)).toHaveCount(0);
});
