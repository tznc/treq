// The + add-comment button sits centered on the edge between the line numbers
// and the code, as on GitHub, in all three code views: the Changes review, a
// commit's diff and the file browser.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, mod, openTab, settle } from "./helpers.ts";

/// Sidebar rows are named by their commit's title, not the branch.
async function openWorkspace(page: Page, title: string) {
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  const row = page.getByRole("button", { name: title, exact: true }).first();
  await expect(row).toBeVisible({ timeout: 60_000 });
  await row.click();
  await settle(page, 800);
}

const GUTTER = /^(Line|Removed line) \d+/;

/// Hovers the row of `plus`, then checks its center is on a gutter's right edge.
async function straddles(page: Page, plus: Locator, name: string, title: string) {
  const box = await plus.boundingBox();
  if (!box) throw new Error("no + button");
  await page.mouse.move(box.x + box.width + 120, box.y + box.height / 2);
  await settle(page, 400);
  await capture(page, {
    name,
    title,
    rest: false,
    clip: { x: Math.max(0, box.x - 160), y: Math.max(0, box.y - 60), width: 520, height: 140 },
    expectations: [
      "The hovered line's + button is centered on the edge between the line numbers and the code",
      "No line number or code text is clipped or shifted by the button",
    ],
  });
  const center = box.x + box.width / 2;
  const gutters = page.getByRole("button", { name: GUTTER });
  const edges = await Promise.all(
    (await gutters.all()).slice(0, 12).map(async (g) => {
      const b = await g.boundingBox();
      return b ? Math.abs(b.x + b.width - center) : Infinity;
    }),
  );
  expect.soft(Math.min(...edges)).toBeLessThanOrEqual(2);
}

test("changes review: + straddles the gutter edge", async ({ page }) => {
  await openWorkspace(page, "feat: alerting logs");
  await openTab(page, "Changes");
  await settle(page, 1500);
  const plus = page.getByRole("button", { name: /^Add comment on .* line \d+$/ }).nth(2);
  await straddles(page, plus, "36-add-comment-01-changes", "Changes review: hovered line's +");
});

test("commit diff: + straddles the gutter edge", async ({ page }) => {
  await openWorkspace(page, "feat: handle empty event messages");
  await openTab(page, "Commits");
  await settle(page, 1500);
  const editDescription = page.getByRole("button", { name: "Edit description" });
  const commit = page.getByRole("button", {
    name: "feat: wire event feed on the home page",
    exact: true,
  });
  if ((await editDescription.count()) === 0) await commit.click({ position: { x: 80, y: 12 } });
  await expect(editDescription).toBeVisible();
  await settle(page, 2000);
  const plus = page.getByRole("button", { name: /^Add comment on .* line \d+$/ }).nth(2);
  await straddles(page, plus, "36-add-comment-02-commits", "Commit diff: hovered line's +");
});

test("file browser: + straddles the gutter edge", async ({ page }) => {
  await openWorkspace(page, "feat: handle empty event messages");
  await openTab(page, "Code");
  await page.keyboard.press(`${mod}+p`);
  const search = page.getByRole("textbox", { name: "Go to file…" });
  await expect(search).toBeVisible();
  await search.fill("README");
  await settle(page, 800);
  await page.keyboard.press("Enter");
  await settle(page, 1500);
  // README.md opens on its Markdown preview.
  await page.getByRole("group", { name: "File browser" }).getByRole("tab", { name: "Code" }).click();
  await settle(page, 800);
  const plus = page.getByRole("button", { name: "Add comment", exact: true }).nth(2);
  await straddles(page, plus, "36-add-comment-03-file-browser", "File browser: hovered line's +");
});
