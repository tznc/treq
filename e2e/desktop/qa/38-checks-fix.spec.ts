// The Checks popover offers a send-icon Fix button beside the GitHub checks
// heading, disabled unless a check fails. feat/empty-event-message fails
// "test"; feat/event-ingest passes every check.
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
  const fix = page.getByRole("button", { name: "Fix failing checks" });
  await expect(fix).toBeVisible();
  await fix.hover();
  await settle(page, 600);
  await expect(page.getByRole("tooltip", { name: "Start an agent to fix the failing checks" })).toBeVisible();
  await capture(page, {
    name: "38-checks-fix-popover",
    title: "Checks popover with a failing check",
    screen: true,
    rest: false,
    expectations: [
      "An outline 'Fix' button with a send icon sits at the right end of the 'GitHub checks' heading row",
      "The failing 'test' check is listed first with a red X",
      "A tooltip under the button reads 'Start an agent to fix the failing checks'",
    ],
  });
  await dismissPopover(page);
});

test("checks-fix: all checks passing disables the Fix button", async ({ page }) => {
  await ready(page);
  await openWorkspace(page, "feat/event-ingest");
  await settle(page, 1500);
  const chip = page.getByRole("button", { name: /^Checks:/ });
  await expect(chip).toBeVisible({ timeout: 15000 });
  await chip.click();
  await settle(page, 1200);
  const fix = page.getByRole("button", { name: "Fix failing checks" });
  await expect(fix).toBeDisabled();
  await fix.hover();
  await settle(page, 600);
  await expect(page.getByRole("tooltip", { name: "No failing checks to fix" })).toBeVisible();
  await capture(page, {
    name: "38-checks-fix-disabled",
    title: "Checks popover with every check passing",
    screen: true,
    rest: false,
    expectations: [
      "The 'Fix' button at the right of the 'GitHub checks · 4/4' heading is greyed out",
      "Every check shows a green check",
      "A tooltip under the button reads 'No failing checks to fix'",
    ],
  });
  await dismissPopover(page);
});
