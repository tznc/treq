// The row's scrollbar has a track of its own under the terminals, so it never
// covers a terminal's last line.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, pickFromMenu, row, settle } from "./helpers.ts";

const BRANCH = "feat/keyvalues-cache";

test("terminal: the row scrollbar sits below the terminals", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Open shell");
  await settle(page, 2500);
  for (let i = 0; i < 3; i++) {
    await page.keyboard.press(`${mod}+\\`);
    await settle(page, 1500);
  }
  const scrollbar = page.getByRole("scrollbar", { name: "Scroll terminals" });
  await expect(scrollbar).toBeVisible();
  const bar = (await scrollbar.boundingBox())!;
  const columns = page.getByRole("group", { name: "Shell terminal" });
  for (let i = 0; i < (await columns.count()); i++) {
    const col = await columns.nth(i).boundingBox();
    if (col) expect(col.y + col.height).toBeLessThanOrEqual(bar.y + 0.5);
  }
  await capture(page, {
    name: "52-terminal-row-scrollbar-01-below-columns",
    title: "Row scrollbar under overflowing terminals",
    expectations: [
      "Several Shell columns overflow the row horizontally",
      "The scrollbar thumb sits in its own strip below the columns",
      "No terminal text or footer line is covered by the scrollbar",
    ],
  });
});
