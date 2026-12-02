// Archiving the open workspace: the sidebar selects its stack parent, and
// the workspace view follows it instead of keeping the archived one drawn.
// Deleting the bookmark makes the Code tab offer Archive (see 98).
// Runs last: it archives the stacked child for the rest of the run.
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { MARKETING, STACK_PARENT } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, row, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

test("archive: the view follows the selection to the stack parent", async ({ page }) => {
  const f = fixture();
  const main = execFileSync("jj", ["-R", f.repo, "log", "--no-graph", "-r", "main", "-T", "commit_id"], {
    encoding: "utf8",
  }).trim();
  const db = new DatabaseSync(join(f.repo, ".treq", "local.db"));
  const { metadata } = db.prepare("SELECT metadata FROM workspaces WHERE branch_name = ?").get(MARKETING) as {
    metadata: string | null;
  };
  const rebased = { ...JSON.parse(metadata ?? "{}"), last_rebased_target_commit: main };
  db.prepare("UPDATE workspaces SET metadata = ? WHERE branch_name = ?").run(JSON.stringify(rebased), MARKETING);
  db.close();
  execFileSync("jj", ["-R", f.repo, "bookmark", "delete", MARKETING]);

  await openWorkspace(page, MARKETING);
  await openTab(page, "Code");
  await settle(page, 1500);
  await capture(page, {
    name: "99-01-before-archive",
    title: "The stacked child open before Archive",
    expectations: [`The header shows ${MARKETING}`],
  });
  await page.getByRole("button", { name: /^Alerts: / }).click();
  await page.getByRole("button", { name: "Archive workspace", exact: true }).click();
  await settle(page, 3000);
  await expect(row(page, MARKETING)).toHaveCount(0);
  await expect(page.getByRole("button", { name: STACK_PARENT, exact: true, selected: true })).toBeVisible();
  await capture(page, {
    name: "99-02-after-archive",
    title: "After Archive",
    expectations: [
      `${MARKETING} is gone from the sidebar and ${STACK_PARENT} is highlighted`,
      `The workspace header and Code tab show ${STACK_PARENT}, not ${MARKETING}`,
    ],
  });
  await expect(page.getByText(MARKETING)).toHaveCount(0);
});
