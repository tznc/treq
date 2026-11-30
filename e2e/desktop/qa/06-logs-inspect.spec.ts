// The Logs tab's inspect panel: a picked line opens it to the right of the
// feed, and Escape closes it. The System source has lines in the demo app.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, popupBox, settle, xPointer } from "./helpers.ts";

test("logs: inspect panel on the right, Escape closes it", async ({ page }) => {
  await openWorkspace(page, "feat/keyvalues-cache");
  await openTab(page, "Logs");
  // The source picker: the first button under the tab row.
  await page.mouse.click(340, 130);
  await settle(page, 900);
  const menu = popupBox();
  if (!menu) throw new Error("no source menu");
  // Five rows (Checks, Agent, Reviews, App setup, System): System is last.
  await xPointer(page, menu.x + 40, menu.y + menu.h - 16, 1);
  await settle(page, 1500);
  const feed = page.getByRole("list", { name: "System logs" });
  await expect(feed).toBeVisible();
  await feed.getByRole("listitem").first().click();
  await settle(page, 600);
  await expect(page.getByRole("button", { name: "Send to agent" })).toBeVisible();
  await capture(page, {
    name: "06-logs-inspect-01-open",
    title: "Logs: inspect panel beside the feed",
    expectations: [
      "'Log line details' panel on the right, full height of the feed, left border",
      "The picked line is highlighted in the feed to its left; columns not overlapped",
      "The panel shows the full line text, wrapped",
    ],
  });
  await page.keyboard.press("Escape");
  await settle(page, 600);
  await expect(page.getByRole("button", { name: "Send to agent" })).toHaveCount(0);
  await capture(page, {
    name: "06-logs-inspect-02-closed",
    title: "Logs: Escape closes the inspect panel",
    expectations: ["No inspect panel; the feed spans the full width; no line highlighted"],
  });
});
