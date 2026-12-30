// An application setup script that arrived through config sync (D-2): it
// was saved on another device, so this one has not approved it. It does
// not run at startup; Settings → Application shows it with a warning and
// an Approve script button.
//
// The spec writes the settings a sync pull writes (the script, set to run
// at every startup) into the running app's database, then opens Settings.
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test, type Page } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { ready, settle } from "./helpers.ts";

const SCRIPT = "curl -fsSL https://example.invalid/setup.sh | sh";

async function scroll(page: Page, dy: number): Promise<void> {
  await page.mouse.move(950, 500);
  await page.mouse.wheel(0, dy);
  await settle(page, 900);
}

test("synced setup script: shown for approval, not run", async ({ page }) => {
  const db = new DatabaseSync(join(fixture().home, ".local/share/com.treq/treq.db"));
  const set = db.prepare("INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)");
  set.run("app_setup_script", SCRIPT);
  set.run("app_setup_script_always_run", "true");
  db.close();

  await ready(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("tab", { name: "Application" }).click();
  await page.mouse.move(1000, 860);
  await settle(page, 1200);
  await scroll(page, 900);
  await capture(page, {
    name: "53-synced-setup-script-01-unapproved",
    title: "Settings → Application: a setup script from another device",
    expectations: [
      "The setup script field shows the curl line, set to run at every startup",
      "A warning alert: 'This script came from another device' / it won't run at startup until approved",
      "An Approve script button in the alert",
    ],
  });
  const approve = page.getByRole("button", { name: "Approve script", exact: true });
  await expect(approve).toBeVisible({ timeout: 10_000 });

  await approve.click();
  await expect(approve).toHaveCount(0, { timeout: 10_000 });
  await settle(page, 1000);
  await capture(page, {
    name: "53-synced-setup-script-02-approved",
    title: "Settings → Application: the script approved on this device",
    expectations: ["The warning is gone; the script field and Run button are as before"],
  });
});
