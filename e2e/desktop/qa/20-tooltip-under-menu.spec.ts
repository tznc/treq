// A tooltip must not show while a menu is open: menus are popup windows,
// so a tooltip drawn in the repo window would sit behind the menu.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { dismissPopover, ready, row, settle } from "./helpers.ts";

test("tooltip-under-menu: no tooltip while a context menu is open", async ({ page }) => {
  await ready(page);
  await settle(page, 2000);

  const target = row(page, "feat/alerting-logs");
  await target.hover();
  await target.click({ button: "right" });
  await settle(page, 800);
  // Move onto the home row's action under the open menu, past the tooltip delay.
  const home = row(page, "main").first();
  await home.hover();
  await home.getByRole("button", { name: "Start agent" }).hover();
  await settle(page, 1500);

  await capture(page, {
    name: "20-tooltip-under-menu",
    title: "Workspace context menu open, pointer on a row action",
    screen: true,
    rest: false,
    expectations: [
      "The workspace context menu is open beside the row",
      "No tooltip shows behind or beside the menu",
    ],
  });
  await expect(page.getByRole("tooltip")).toHaveCount(0);

  // Once the menu closes, tooltips come back.
  await dismissPopover(page);
  await row(page, "feat/keyvalues-cache").hover();
  await settle(page, 1500);
  await expect(page.getByRole("tooltip")).toHaveCount(1);
});
