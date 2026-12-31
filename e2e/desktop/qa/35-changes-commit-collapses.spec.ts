// Committing from the Changes tab folds the committed files' diff cards, so
// what is left to review stands out. Runs on the alerting workspace's
// uncommitted edits (qa/launch.ts).
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, openTab, settle } from "./helpers.ts";

test("changes: a commit collapses the committed files", async ({ page }) => {
  // The sidebar names a workspace by its title.
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  const row = page.getByRole("button", {
    name: "feat: alerting logs",
    exact: true,
  });
  await expect(row).toBeVisible({ timeout: 60_000 });
  await row.click();
  await settle(page, 800);
  await openTab(page, "Changes");
  await page.mouse.move(900, 600);
  await settle(page, 1500);
  await capture(page, {
    name: "35-commit-collapse-01-before",
    title: "Uncommitted files, cards open",
    expectations: [
      "The diff shows alerting.ts and levels.ts with their lines open",
    ],
  });

  await page
    .getByRole("textbox", { name: "Message" })
    .fill("feat: add alert levels");
  await page.getByRole("button", { name: "Commit", exact: true }).click();
  await expect(
    page.getByRole("status", { name: "No changes", exact: true }),
  ).toBeVisible({
    timeout: 15_000,
  });
  await page.mouse.move(900, 600);
  await settle(page, 1500);
  await capture(page, {
    name: "35-commit-collapse-02-after",
    title: "After the commit: the committed cards are collapsed",
    expectations: [
      "Changes says 'No changes'",
      "alerting.ts and levels.ts cards show only their headers, chevrons pointing right",
      "events.json, committed before, stays open",
    ],
  });
});
