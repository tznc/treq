// Dragging the divider between two terminals narrows one well past the share
// of the row it opens with.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, pickFromMenu, row, settle } from "./helpers.ts";

const BRANCH = "feat/keyvalues-cache";

test("terminal: the divider narrows a column to its floor", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Start agent");
  await settle(page, 3000);
  await page.keyboard.press(`${mod}+\\`);
  await settle(page, 2500);
  const columns = page.getByRole("group", { name: / terminal$/ });
  await expect(columns).toHaveCount(2);
  const box = async (i: number) => (await columns.nth(i).boundingBox())!;
  const drag = async (to: number) => {
    const left = await box(0);
    const y = left.y + left.height / 2;
    await page.mouse.move(left.x + left.width + 2, y);
    await page.mouse.down();
    await page.mouse.move(to, y, { steps: 10 });
    await page.mouse.up();
    await settle(page, 800);
  };
  await capture(page, {
    name: "47-terminal-narrow-column-01-opened",
    title: "Two terminals as they open",
    expectations: ["The two columns split the row evenly"],
  });

  const opened = await box(0);
  const total = opened.width + (await box(1)).width;
  await drag(opened.x + total * 0.2);
  expect((await box(0)).width).toBeLessThan(total * 0.25);
  await capture(page, {
    name: "47-terminal-narrow-column-02-narrowed",
    title: "Left terminal dragged to a fifth of the row",
    expectations: [
      "The left column is about a fifth of the row and the right one fills the rest",
      "No scrollbar shows under the row",
    ],
  });

  await drag(opened.x);
  await capture(page, {
    name: "47-terminal-narrow-column-03-floor",
    title: "Left terminal dragged as far as it goes",
    expectations: [
      "The left column stays about 120px wide",
      "Its search and close buttons are whole and inside the column",
    ],
  });
});
