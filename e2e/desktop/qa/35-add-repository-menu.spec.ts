// "Add Repository…" lives in the project menu, not on the home row's menu.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, menuBox, ready, row, settle } from "./helpers.ts";

test("add-repository: offered in the project menu, not the home-row menu", async ({ page }) => {
  await ready(page);
  await page.getByRole("button", { name: /^Project: / }).click();
  await settle(page, 1000);
  if (!(await menuBox(page))) throw new Error("no project menu");
  await expect(page.getByRole("menuitem", { name: "Add Repository…" })).toBeVisible();
  await capture(page, {
    name: "35-01-project-menu",
    title: "Project menu",
    rest: false,
    expectations: [
      "The project menu shows 'Add Repository…' with a folder-plus icon",
      "'Add Repository…' sits above 'Save Project…' (or 'Rename Project…')",
      "'New Window…' is still the last item",
    ],
  });
  await page.keyboard.press("Escape");

  await home(page);
  await row(page, "main").first().click({ button: "right" });
  await settle(page, 1000);
  if (!(await menuBox(page))) throw new Error("no home-row menu");
  await expect(page.getByRole("menuitem", { name: "Sync with remote" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Add Repository…" })).toHaveCount(0);
  await capture(page, {
    name: "35-02-home-row-menu",
    title: "Home-row menu",
    rest: false,
    expectations: [
      "The home-row menu shows Switch Branch..., Sync with remote, the path items and Open in…",
      "'Add Repository…' is not in this menu",
    ],
  });
});
