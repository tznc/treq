// Cmd+P searches every repository of the project, each result naming its
// repository under the path; picking one from a supporting repository opens
// it there.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, mod, settle } from "./helpers.ts";

test("file-picker-all-repos: results from every repo, with the repo as subtext", async ({ page }) => {
  await home(page);
  await page.keyboard.press(`${mod}+p`);
  const input = page.getByPlaceholder("Go to file…");
  await expect(input).toBeVisible();
  await page.keyboard.type("README");
  await settle(page, 1000);
  const options = page.getByRole("option", { name: "README.md" });
  await expect(options).toHaveCount(2);
  await capture(page, {
    name: "27-01-results-from-every-repo",
    title: "Go to file: README matches in event-bus and docs-site",
    expectations: [
      "Each result is one line: the path in mono on the left, its repository's name in muted text on the right",
      "README.md is listed twice, once under event-bus and once under docs-site",
    ],
  });

  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await settle(page, 1500);
  await expect(input).toBeHidden();
  await capture(page, {
    name: "27-02-opened-in-docs-site",
    title: "The docs-site README opened in its own repository",
    expectations: [
      "The window shows docs-site as the active repository",
      "The Code tab's file view shows docs-site's README ('Lorem ipsum docs.')",
    ],
  });
});
