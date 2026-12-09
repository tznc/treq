// Cloud sandboxes preview: the Pro previews carry a PRO badge, and turning
// Cloud sandboxes off takes the Machines tab out of Settings.
import { expect, test, type Page } from "@playwright/test";
import { capture } from "./capture.ts";
import { ready, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

async function featurePreview(page: Page): Promise<void> {
  await ready(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("tab", { name: "Feature preview" }).click();
  await expect(page.getByRole("tab", { name: "Feature preview", selected: true })).toBeVisible();
  await page.mouse.move(1000, 860);
  await settle(page, 1200);
}

test("cloud sandboxes preview hides the Machines tab", async ({ page }) => {
  await featurePreview(page);
  const toggle = page.getByRole("switch", { name: "Cloud sandboxes" });
  const machines = page.getByRole("tab", { name: "Machines" });
  // Dev builds start with every preview on.
  await expect(machines).toBeVisible();
  await capture(page, {
    name: "40-cloud-sandboxes-01-on",
    title: "Feature preview: Cloud sandboxes on",
    expectations: [
      "Linear integration and Cloud sandboxes rows each show a PRO badge after the title",
      "No other row has a PRO badge",
      "Machines is listed in the Settings nav",
    ],
  });
  await toggle.click();
  await expect(machines).toHaveCount(0);
  await settle(page, 800);
  await capture(page, {
    name: "40-cloud-sandboxes-02-off",
    title: "Feature preview: Cloud sandboxes off",
    expectations: [
      "The Cloud sandboxes switch is off",
      "Machines is gone from the Settings nav; Account is followed by Integrations",
    ],
  });
  // Leave the app as the other specs expect it.
  await toggle.click();
  await expect(machines).toBeVisible();
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await settle(page, 800);
});
