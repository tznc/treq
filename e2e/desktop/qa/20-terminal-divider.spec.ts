// The last divider between two terminals: dragged left, it widens the
// rightmost terminal and keeps the left one as wide as it was.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, row, settle } from "./helpers.ts";

const BRANCH = "feat/keyvalues-cache";

test("terminal: dragging the last divider left widens the right terminal", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await row(page, BRANCH).getByRole("button", { name: "Open shell" }).click();
  await settle(page, 2500);
  await page.keyboard.press(`${mod}+\\`);
  await settle(page, 2500);
  const terminals = page.getByLabel("Terminal", { exact: true });
  await expect(terminals).toHaveCount(2);
  const left = (await terminals.nth(0).boundingBox())!;
  const right = (await terminals.nth(1).boundingBox())!;
  await capture(page, {
    name: "20-terminal-divider-01-before",
    title: "Two terminals, before the drag",
    expectations: ["Two shell columns share the row about evenly, with a divider between them"],
  });

  // The divider sits between the left grid's right edge and the right one's left edge.
  const x = (left.x + left.width + right.x) / 2;
  const y = left.y + left.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  for (let i = 1; i <= 10; i++) await page.mouse.move(x - i * 20, y);
  await page.mouse.up();
  await settle(page, 800);

  const right2 = (await terminals.nth(1).boundingBox())!;
  expect(Math.round(right2.width - right.width)).toBe(200);
  expect(Math.round(right2.x + right2.width)).toBe(Math.round(right.x + right.width));
  await capture(page, {
    name: "20-terminal-divider-02-after",
    title: "After dragging the last divider 200px left",
    expectations: [
      "The right terminal is wider and still ends at the pane's right edge",
      "The left terminal is partly scrolled out of view at the left, not narrowed",
      "A scrollbar under the row shows it overflows, with the thumb at its right end",
    ],
  });
});
