// The Checks popover offers a send-icon Fix button beside the GitHub checks
// heading while any check fails. feat/empty-event-message fails "test".
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { dismissPopover, openWorkspace, ready, settle } from "./helpers.ts";

test("checks-fix: failing checks offer a Fix button", async ({ page }) => {
  await ready(page);
  await openWorkspace(page, "feat/empty-event-message");
  await settle(page, 1500);
  const chip = page.getByRole("button", { name: /^Checks:/ });
  await expect(chip).toBeVisible({ timeout: 15000 });
  await chip.click();
  await settle(page, 1200);
  await expect(page.getByRole("button", { name: "Fix failing checks" })).toBeVisible();
  await capture(page, {
    name: "38-checks-fix-popover",
    title: "Checks popover with a failing check",
    screen: true,
    rest: false,
    expectations: [
      "A send (paper plane) icon button sits at the right end of the 'GitHub checks' heading row",
      "The failing 'test' check is listed first with a red X",
    ],
  });
  await dismissPopover(page);
});
