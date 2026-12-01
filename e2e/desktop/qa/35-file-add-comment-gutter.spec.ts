// The file view's "+" add-comment button has its own gutter column: on a
// hovered line it sits beside the line number, never over it.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, settle } from "./helpers.ts";

test("file view: add-comment button beside the line number", async ({ page }) => {
  await openWorkspace(page, "feat/empty-event-message");
  await openTab(page, "Code");
  await page.keyboard.press(`${mod}+p`);
  await page.getByRole("textbox", { name: "Go to file…" }).fill("README");
  await settle(page, 800);
  await page.keyboard.press("Enter");
  await settle(page, 1500);

  const gutter = page.getByRole("button", { name: "Line 5", exact: true });
  const button = page.getByRole("button", { name: "Add comment" }).nth(4);
  await gutter.hover();
  await settle(page, 400);
  const g = await gutter.boundingBox();
  const b = await button.boundingBox();
  expect(g).not.toBeNull();
  expect(b).not.toBeNull();

  await capture(page, {
    name: "35-file-add-comment-01-hovered-line",
    title: "Hovered line 5: + button beside the number",
    rest: false,
    clip: { x: g!.x - 8, y: g!.y - 60, width: 360, height: 140 },
    expectations: [
      "Line 5's number is fully readable; the blue + button sits to its right, not over it",
      "Line numbers of other lines stay right-aligned in one column",
      "Code text starts after the + column on every line",
    ],
  });
});
