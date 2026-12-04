// The comment box under a file browser line sits on the plain background:
// the line's highlight stops at the line and does not wash over the box.
import { expect, test, type Page } from "@playwright/test";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, settle } from "./helpers.ts";

const WORKSPACE = "feat: keyvalues cache";

test.describe.configure({ mode: "serial" });

async function openReadmeCode(page: Page) {
  await openWorkspace(page, WORKSPACE);
  await openTab(page, "Code");
  await page.keyboard.press(`${mod}+p`);
  const search = page.getByRole("textbox", { name: "Go to file…" });
  await expect(search).toBeVisible();
  await search.fill("README");
  await settle(page, 800);
  await page.keyboard.press("Enter");
  await settle(page, 1500);
  const code = page.getByTestId("markdown-code");
  if (await code.isVisible().catch(() => false)) {
    await code.click();
    await settle(page, 800);
  }
}

test("file browser: the comment box is not highlighted", async ({ page }) => {
  await openReadmeCode(page);
  const line = page.getByRole("button", { name: "Line 3", exact: true });
  await line.hover();
  await settle(page, 300);
  await page.getByTestId("add-comment-3").click();
  await settle(page, 600);
  const input = page.getByTestId("comment-input");
  await expect(input).toBeVisible();
  await page.keyboard.type("modify the sql to");
  await settle(page, 400);
  await capture(page, {
    name: "36-file-browser-comment-01-input",
    title: "Add a comment on line 3 of README.md",
    expectations: [
      "Line 3 keeps its highlight fill",
      "The area around the comment box under line 3 is the plain editor background, not amber or the selection fill",
    ],
  });
  await page.keyboard.press(`${mod}+Enter`);
  await expect(input).toHaveCount(0);
  await settle(page, 600);
  await capture(page, {
    name: "36-file-browser-comment-02-saved",
    title: "The saved comment under line 3",
    expectations: [
      "Line 3 has the amber commented-line fill",
      "The saved comment card sits on the plain background, not amber",
    ],
  });
});
