// The GitHub view's header switches between the project's repositories:
// the demo project's main repository and its supporting docs-site.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, settle } from "./helpers.ts";

test("github-repo-switcher: header menu switches the repository", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await expect(page.getByRole("button", { name: "GitHub", exact: true })).toBeVisible({
    timeout: 60_000,
  });
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  await settle(page, 2000);
  const switcher = page.getByRole("button", { name: /^Repository: / });
  await expect(switcher).toBeVisible();
  await capture(page, {
    name: "45-github-repo-switcher-01-closed",
    title: "GitHub header with the repository switcher",
    expectations: [
      "The header shows an outline picker holding the repository's owner/repo and a trailing chevron",
      "The issues list shows under the header as before",
    ],
  });

  await switcher.click();
  await settle(page, 800);
  const items = page.getByRole("menuitem");
  await expect(items).toHaveCount(2);
  await capture(page, {
    name: "45-github-repo-switcher-02-open",
    title: "Repository switcher open",
    expectations: [
      "A menu under the picker, headed Repository, lists the main repository and docs-site, each with its path",
      "The repository on screen has a check",
    ],
  });

  await items.nth(1).click();
  await settle(page, 2000);
  await expect(page.getByRole("menuitem")).toHaveCount(0);
  await capture(page, {
    name: "45-github-repo-switcher-03-switched",
    title: "GitHub view on docs-site",
    expectations: [
      "The menu is closed and the picker shows docs-site, which has no GitHub remote",
      "The sidebar's selection is unchanged: only the GitHub view switched",
    ],
  });
});
