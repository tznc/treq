// The file browser's tree resizes by dragging its right edge, and a double
// click on the edge puts it back to its 288px default.
import { expect, test, type Page } from "@playwright/test";
import { capture } from "./capture.ts";
import { mod, openTab, ready, row, settle } from "./helpers.ts";

// The sidebar names the feat/empty-event-message workspace by its title.
const WORKSPACE = "feat: handle empty event messages";

test.describe.configure({ mode: "serial" });

async function openBrowser(page: Page) {
  await ready(page);
  await row(page, WORKSPACE).click();
  await settle(page, 800);
  await openTab(page, "Code");
  await page.keyboard.press(`${mod}+p`);
  const search = page.getByRole("textbox", { name: "Go to file…" });
  await expect(search).toBeVisible();
  await search.fill("README");
  await settle(page, 800);
  await page.keyboard.press("Enter");
  await settle(page, 1500);
}

async function panel(page: Page) {
  const box = await page.getByTestId("file-tree-panel").boundingBox();
  if (!box) throw new Error("file tree not drawn");
  return box;
}

async function edge(page: Page) {
  const box = await page.getByTestId("file-tree-resize-handle").boundingBox();
  if (!box) throw new Error("file tree edge not drawn");
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

test("file browser: the tree starts at its default width", async ({ page }) => {
  await openBrowser(page);
  expect(Math.round((await panel(page)).width)).toBe(288);
  await capture(page, {
    name: "36-file-browser-resize-01-default",
    title: "File browser tree at its default width",
    expectations: ["The file tree is about 288px wide, long file names end in an ellipsis"],
  });
});

test("file browser: dragging the tree's edge widens it", async ({ page }) => {
  const left = (await panel(page)).x;
  const from = await edge(page);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(left + 480, from.y, { steps: 8 });
  await page.mouse.up();
  await settle(page, 600);
  expect(Math.round((await panel(page)).width)).toBe(480);
  await capture(page, {
    name: "36-file-browser-resize-02-wider",
    title: "File browser tree dragged to 480px",
    expectations: [
      "The file tree is visibly wider than in the default capture",
      "The file view shrinks to fit beside it, with no overlap or clipped header",
    ],
  });
});

test("file browser: double-clicking the edge resets the width", async ({ page }) => {
  const at = await edge(page);
  await page.mouse.dblclick(at.x, at.y);
  await settle(page, 600);
  expect(Math.round((await panel(page)).width)).toBe(288);
  await capture(page, {
    name: "36-file-browser-resize-03-reset",
    title: "File browser tree after double-clicking its edge",
    expectations: ["The file tree is back to the default width, matching the first capture"],
  });
});
