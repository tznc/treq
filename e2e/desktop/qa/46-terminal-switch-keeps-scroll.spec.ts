// Switching to a workspace whose terminal is already in view keeps the
// terminal row where it is, instead of jumping to the workspace's left-most
// terminal.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { type Page } from "@playwright/test";
import { focusMain, mod, pickFromMenu, row as anyRow, settle } from "./helpers.ts";

/** The sidebar row, not the Code tab's commit list item of the same name. */
const row = (page: Page, name: string) => anyRow(page, name).first();

// Sidebar rows are named by their PR titles in the demo repository.
const A = "feat: keyvalues cache";
const B = "feat: handle empty event messages";

test("terminal: switching to a workspace in view keeps the row's scroll", async ({ page }) => {
  // Four shells for A, then one for B at the right end of the row.
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await expect(row(page, A)).toBeVisible({ timeout: 60_000 });
  await row(page, A).click();
  await settle(page, 1500);
  await row(page, A).hover();
  await pickFromMenu(page, row(page, A), "Open shell");
  await settle(page, 2500);
  for (let i = 0; i < 3; i++) {
    await page.keyboard.press(`${mod}+\\`);
    await settle(page, 1500);
  }
  await row(page, B).click();
  await settle(page, 1500);
  await row(page, B).hover();
  await pickFromMenu(page, row(page, B), "Open shell");
  await settle(page, 2500);

  const shells = page.getByRole("group", { name: "Shell terminal" });
  await expect(shells).toHaveCount(5);
  const lastA = shells.nth(3);
  const firstA = shells.first();
  const x = async () => (await lastA.boundingBox())!.x;
  // B's shell was revealed at the right end: A's first shell is scrolled out.
  expect((await firstA.boundingBox())!.x).toBeLessThan(0);
  const before = await x();
  await capture(page, {
    name: "46-terminal-switch-keeps-scroll-01-on-b",
    title: `On ${B}, row scrolled to its shell`,
    expectations: [
      `${B}'s shell is the right-most column, fully in view`,
      `${A}'s first shells are scrolled off to the left`,
    ],
  });

  await row(page, A).click();
  await settle(page, 1500);
  await capture(page, {
    name: "46-terminal-switch-keeps-scroll-02-back-on-a",
    title: `Back on ${A}: the row did not move`,
    expectations: [
      "The terminal row is at the same scroll position as the previous capture",
      `${A}'s shell that was in view is now the active column; its first shell stays off-screen`,
    ],
  });
  expect(await x()).toBe(before);
  expect((await firstA.boundingBox())!.x).toBeLessThan(0);
});
