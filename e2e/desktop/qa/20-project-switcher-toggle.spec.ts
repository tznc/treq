// The project switcher toggles: a click opens its menu, a second click on
// the button closes it, a third opens it again.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, menuBox, settle } from "./helpers.ts";

test("project switcher: a second click closes its menu", async ({ page }) => {
  await home(page);
  const button = page.getByRole("button", { name: /^Project: / });

  await button.click();
  await settle(page, 800);
  expect(await menuBox(page)).not.toBeNull();
  await expect(page.getByRole("button", { name: /^Project: /, expanded: true })).toBeVisible();
  await capture(page, {
    name: "20-project-switcher-01-open",
    title: "First click: menu open",
    expectations: ["The project menu is open under the button", "The chevron points up"],
  });

  await button.click();
  await settle(page, 800);
  expect(await menuBox(page)).toBeNull();
  await expect(page.getByRole("button", { name: /^Project: /, expanded: false })).toBeVisible();
  await capture(page, {
    name: "20-project-switcher-02-closed",
    title: "Second click: menu closed",
    expectations: ["No project menu is open", "The chevron points down"],
  });

  await button.click();
  await settle(page, 800);
  expect(await menuBox(page)).not.toBeNull();
  await capture(page, {
    name: "20-project-switcher-03-reopened",
    title: "Third click: menu open again",
    expectations: ["The project menu is open under the button"],
  });
});
