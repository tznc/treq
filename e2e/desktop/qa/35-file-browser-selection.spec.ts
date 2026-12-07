// The file view selects like an editor: a drag down the line numbers picks
// lines for a comment, and a drag across the code selects its text, which
// Ctrl+C copies.
import { execFileSync } from "node:child_process";
import { expect, test, type Page } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, mod, openTab, openWorkspace, row, settle } from "./helpers.ts";

const BRANCH = "feat/empty-event-message";

test.describe.configure({ mode: "serial" });

async function openReadme(page: Page) {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Code");
  await page.keyboard.press(`${mod}+p`);
  const search = page.getByRole("textbox", { name: "Go to file…" });
  await expect(search).toBeVisible();
  await search.fill("README");
  await settle(page, 800);
  await page.keyboard.press("Enter");
  await settle(page, 1500);
}

async function gutter(page: Page, n: number) {
  const box = await page.getByRole("button", { name: `Line ${n}`, exact: true }).boundingBox();
  if (!box) throw new Error(`no gutter for line ${n}`);
  return box;
}

async function drag(page: Page, from: { x: number; y: number }, to: { x: number; y: number }) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  for (let i = 1; i <= 6; i++) {
    await page.mouse.move(from.x + ((to.x - from.x) * i) / 6, from.y + ((to.y - from.y) * i) / 6);
    await settle(page, 60);
  }
  await page.mouse.up();
  await settle(page, 400);
}

test("file browser: drag the line numbers to select lines", async ({ page }) => {
  await openReadme(page);
  const [first, last] = [await gutter(page, 1), await gutter(page, 4)];
  // On the number itself, left of where the add-comment button shows.
  const x = first.x + 8;
  await drag(page, { x, y: first.y + first.height / 2 }, { x, y: last.y + last.height / 2 });
  await capture(page, {
    name: "35-file-browser-01-lines",
    title: "Drag down the line numbers of README.md",
    expectations: [
      "Lines 1 to 4 share one selection fill, from the gutter across the code",
      "Each line number is visible, beside its own add-comment column, not under the + button",
    ],
  });
});

test("file browser: drag across code selects and copies its text", async ({ page }) => {
  // README.md is still open, lines 1 to 4 picked, from the test above.
  const [first, third] = [await gutter(page, 1), await gutter(page, 3)];
  const left = first.x + first.width + 2;
  await drag(
    page,
    { x: left, y: first.y + first.height / 2 },
    { x: left + 160, y: third.y + third.height / 2 },
  );
  await capture(page, {
    name: "35-file-browser-02-text",
    title: "Drag across the code of README.md",
    expectations: [
      "Text from the start of line 1 to partway through line 3 has a text-selection highlight",
      "The text highlight is drawn over lines 1 to 4, still picked from the line-number drag",
    ],
  });
  await page.keyboard.press(`${mod}+c`);
  await settle(page, 300);
  const copied = execFileSync("xclip", ["-o", "-selection", "clipboard"], {
    env: { ...process.env },
  }).toString();
  // Line 2 is blank: the copy keeps it.
  expect(copied).toMatch(/^# event-bus\n\nLorem ipsum /);
});

// The home repository has no workspace; its comments are kept all the same.
// Sidebar rows are named by workspace title, so this opens rows directly.
const WORKSPACE = "feat: ingest Discord and Slack events";

async function openRow(page: Page, name: string) {
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await expect(row(page, name).first()).toBeVisible({ timeout: 60_000 });
  await page.keyboard.press("Escape");
  await row(page, name).first().click();
  await page.getByTestId("workspace-tab-overview").click();
  await settle(page, 1500);
}

async function openHomeReadmeCode(page: Page) {
  await openRow(page, "main");
  await page.keyboard.press(`${mod}+p`);
  const search = page.getByRole("textbox", { name: "Go to file…" });
  await expect(search).toBeVisible();
  await search.fill("README");
  await settle(page, 800);
  await page.keyboard.press("Enter");
  await settle(page, 1500);
  await page.getByTestId("markdown-code").click();
  await settle(page, 800);
}

test("file browser: a comment in the home repository stays", async ({ page }) => {
  await openHomeReadmeCode(page);
  const line = await gutter(page, 1);
  await page.mouse.move(line.x + line.width / 2, line.y + line.height / 2);
  await settle(page, 300);
  await page.getByTestId("add-comment-1").click();
  await page.keyboard.type("Say who this is for");
  await page.getByTestId("comment-submit").click();
  await settle(page, 1200);
  await expect(page.getByText("1 comment pending")).toBeVisible();
  await expect(page.getByRole("button", { name: "Edit comment" })).toBeVisible();
  await capture(page, {
    name: "35-file-browser-03-home-comment",
    title: "Comment on line 1 of README.md in the home repository",
    expectations: [
      "The comment 'Say who this is for' shows under line 1, which has the commented fill",
      "The review bar reads '1 comment pending'",
    ],
  });

  await openRow(page, WORKSPACE);
  await openHomeReadmeCode(page);
  await expect(page.getByText("1 comment pending")).toBeVisible();
  await expect(page.getByRole("button", { name: "Edit comment" })).toBeVisible();
  await capture(page, {
    name: "35-file-browser-04-home-comment-kept",
    title: "Back in the home repository after visiting a workspace",
    expectations: [
      "The comment 'Say who this is for' is still under line 1 of README.md",
      "The review bar still reads '1 comment pending'",
    ],
  });
});
