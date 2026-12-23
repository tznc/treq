// A workspace whose newest commit is dated later is scheduled work: the
// sidebar draws a clock in place of its branch icon, and its tooltip says
// when the work is ready.
import { expect, test } from "@playwright/test";
import { CACHE } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, ready, row, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

test("sidebar-scheduled: clock icon and ready-time tooltip", async ({ page }) => {
  await ready(page);
  await settle(page, 3000);

  // Shift the cache workspace's tip two days ahead through its Commits tab.
  await openWorkspace(page, CACHE);
  await openTab(page, "Commits");
  await settle(page, 1500);
  // Unfold the tip commit: a click on its title shows its edit icons.
  await page
    .getByRole("button", { name: "test cache misses", exact: true })
    .click({ position: { x: 80, y: 12 } });
  await page.getByRole("button", { name: "Edit timestamp" }).first().click();
  await expect(page.getByText("Edit commit timestamp")).toBeVisible();
  const days = page.getByRole("textbox").first();
  await days.click();
  await page.keyboard.type("2");
  await page.getByRole("button", { name: "Apply" }).click();
  await expect(page.getByText("Edit commit timestamp")).toHaveCount(0, { timeout: 15_000 });
  await expect(page.getByRole("img", { name: "Scheduled" })).toHaveCount(1, { timeout: 15_000 });

  const box = await row(page, CACHE).boundingBox();
  if (!box) throw new Error("row not drawn");
  await capture(page, {
    name: "21-sidebar-scheduled-row",
    title: "Scheduled workspace row beside unscheduled ones",
    clip: { x: 0, y: Math.max(0, box.y - 100), width: box.x + box.width + 8, height: 220 },
    expectations: [
      "feat/keyvalues-cache shows a clock icon where other rows show the branch icon",
      "Other workspace rows keep their branch icons",
    ],
  });

  await row(page, CACHE).hover();
  await settle(page, 1500);
  await capture(page, {
    name: "21-sidebar-scheduled-tooltip",
    title: "Scheduled workspace tooltip",
    screen: true,
    rest: false,
    expectations: [
      "Tooltip names feat/keyvalues-cache",
      "A clock line reads 'Scheduled: ready in 1 day (<date two days ahead>)'",
    ],
  });
});
