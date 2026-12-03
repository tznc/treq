// "Add Repository…" lives in the project menu, not on the home row's menu.
import { test } from "@playwright/test";
import { capture } from "./capture.ts";
import { dismissPopover, home, popupBox, ready, row, settle } from "./helpers.ts";

test("add-repository: offered in the project menu, not the home-row menu", async ({ page }) => {
  await ready(page);
  await page.getByRole("button", { name: /^Project: / }).click();
  await settle(page, 1000);
  if (!popupBox()) throw new Error("no project menu");
  await capture(page, {
    name: "35-01-project-menu",
    title: "Project menu",
    screen: true,
    rest: false,
    expectations: [
      "The project menu lists projects, a separator, then 'Add Repository…' with a folder-plus icon",
      "'Add Repository…' sits above 'Save Project…' (or 'Rename Project…')",
      "'New Window…' is still the last item",
    ],
  });
  await dismissPopover(page);

  await home(page);
  await row(page, "main").first().click({ button: "right" });
  await settle(page, 1000);
  if (!popupBox()) throw new Error("no home-row menu");
  await capture(page, {
    name: "35-02-home-row-menu",
    title: "Home-row menu",
    screen: true,
    rest: false,
    expectations: [
      "The home-row menu shows Switch Branch..., Sync with remote, the path items and Open in…",
      "'Add Repository…' is not in this menu",
    ],
  });
});
