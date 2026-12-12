// TREQ-45: an alert in the Code tab's alerts popover shows the workspace
// setup script's state; View logs opens the Logs tab on the setup script's run.
// The script runs only in a trusted repository: before that the alert reads
// skipped and offers Trust repository.
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, type Locator, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, settle } from "./helpers.ts";

const BRANCH = "feat/empty-event-message";

test("setup-output: Code tab setup alert", async ({ page }) => {
  const config = join(fixture().repo, ".treq", "config.yaml");
  writeFileSync(
    config,
    `setup_script: ${JSON.stringify(
      "echo installing deps\necho 'error: lockfile out of date' 1>&2\nexit 1",
    )}\n`,
  );
  try {
    // The workspace predates the setup script, so it reads as pending (which
    // disables the alert's re-run button); the palette runs it regardless.
    await openWorkspace(page, BRANCH);
    await page.keyboard.press(`${mod}+k`);
    const palette = page;
    await palette.getByRole("textbox", { name: "Type a command or search…" }).fill("setup");
    await palette.getByRole("option", { name: "Re-run setup script" }).click();
    await settle(page, 3000);
    await page.keyboard.press("Escape");
    await openTab(page, "Code");
    const alerts = page.getByRole("button", { name: /^Alerts/ });
    await expect(alerts).toBeVisible({ timeout: 30_000 });
    // The alert changes once a run ends; reopen the popover until it shows.
    const reveal = async (button: Locator) => {
      await expect(async () => {
        if ((await button.count()) === 0) {
          await page.keyboard.press("Escape");
          await alerts.click();
        }
        await expect(button).toBeVisible({ timeout: 2_000 });
      }).toPass({ timeout: 30_000 });
    };

    // The demo repository is not trusted yet, so the script did not run.
    const trust = page.getByRole("button", { name: "Trust repository" });
    await reveal(trust);
    await expect(page.getByRole("button", { name: "View logs" })).toHaveCount(0);
    await settle(page, 1000);
    await capture(page, {
      name: "25-setup-output-01-skipped",
      title: "Code tab: setup script skipped in an untrusted repository",
      expectations: [
        "The alerts popover holds an amber alert reading 'Workspace setup script skipped' / 'Treq runs it only in a repository you trust. Trust this one, then re-run it.'",
        "Its actions are 'Trust repository' and 'Re-run setup script'; there is no 'View logs'",
      ],
    });

    await trust.click();
    const rerun = page.getByRole("button", { name: "Re-run setup script" });
    await reveal(rerun);
    await rerun.click();
    const viewLogs = page.getByRole("button", { name: "View logs" });
    await reveal(viewLogs);
    await settle(page, 1000);
    await capture(page, {
      name: "25-setup-output-02-alert",
      title: "Code tab: failed setup script alert",
      expectations: [
        "The alerts popover under the alerts button holds a red alert reading 'Workspace setup script failed' / 'Checks can still run.'",
        "Its actions are 'View logs' and 'Re-run setup script'; no script output shows on the Code tab",
      ],
    });

    await viewLogs.click();
    await expect(page.getByRole("tab", { name: /^Logs/, selected: true })).toBeVisible();
    // Log lines are drawn text, not observable elements: let them load.
    await settle(page, 3000);
    await capture(page, {
      name: "25-setup-output-03-logs",
      title: "Logs tab: the setup script's run",
      expectations: [
        "The Logs tab is selected, and its check filter reads 'Setup script'",
        "The log lines are the setup script's: 'installing deps' and the stderr 'error: lockfile out of date'",
      ],
    });
  } finally {
    rmSync(config, { force: true });
  }
});
