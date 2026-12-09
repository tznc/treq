// The Code tab's file list leaves out the .git and .jj directories.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

test("code-git: the Code tab hides version control directories", async ({ page }) => {
  await home(page);
  // Untouched entries fold behind this toggle; on main every entry is.
  await page.getByRole("button", { name: /^Show \d+ unchanged files?$/ }).click();
  await settle(page, 2000);
  await capture(page, {
    name: "15-code-git-hidden",
    title: "Home Code tab's file list",
    expectations: ["The file list shows packages, .gitignore and README.md, with no .git or .jj row"],
  });
  const entry = (name: string) => page.getByRole("button", { name, exact: true });
  await expect(entry("README.md")).toBeVisible();
  await expect(entry(".git")).toHaveCount(0);
  await expect(entry(".jj")).toHaveCount(0);
});
