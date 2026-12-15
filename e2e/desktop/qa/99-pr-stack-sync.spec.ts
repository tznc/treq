// Stacks follow GitHub: when the pull request under a stacked workspace is
// merged, the PR status poll moves the workspace onto the merged
// workspace's own target, but the sidebar keeps it nested under the merged
// base. Archiving the base keeps the stack whole, with the base drawn in
// archived mode. Runs last: the move stays in the demo repository.
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { home, openWorkspace, ready, row, settle } from "./helpers.ts";

const PARENT = "feat/event-ingest";
const CHILD = "feat/empty-event-message";
const overrides = () => join(fixture().home, "fake-gh-prs.json");

test.describe.configure({ mode: "serial" });
test.afterAll(() => rmSync(overrides(), { force: true }));

/** The child workspace's rebase target, from the repository's database. */
function childTarget(): string | null {
  const db = new DatabaseSync(join(fixture().repo, ".treq/local.db"));
  const row = db
    .prepare("SELECT target_branch FROM workspaces WHERE branch_name = ?")
    .get(CHILD) as { target_branch: string | null } | undefined;
  db.close();
  return row?.target_branch ?? null;
}

test("pr-stack-sync: a merged base keeps its stack, archived or not", async ({ page }) => {
  test.setTimeout(300_000);
  await ready(page);
  await home(page);
  await settle(page, 3000);
  expect(childTarget()).toBe(PARENT);
  await capture(page, {
    name: "99-pr-stack-sync-before",
    title: "Stacked workspace before its base PR merges",
    clip: { x: 0, y: 0, width: 300, height: 520 },
    expectations: [
      `${CHILD} is indented under ${PARENT} in the WORKSPACES list`,
    ],
  });

  // #412 (feat/event-ingest) merges on GitHub; the next PR poll sees it.
  writeFileSync(overrides(), JSON.stringify({ [PARENT]: { state: "MERGED" } }));
  await expect
    .poll(childTarget, { timeout: 180_000, intervals: [2000] })
    .toBe("main");
  await settle(page, 1500);
  await capture(page, {
    name: "99-pr-stack-sync-after",
    title: "The child rebases on main but stays under the merged base",
    clip: { x: 0, y: 0, width: 300, height: 520 },
    expectations: [
      `${CHILD} is still indented under ${PARENT}; ${PARENT} did not move to the bottom`,
      `${PARENT} shows the merged (purple) branch icon; no row is clipped or overlapping`,
    ],
  });

  // Archive the merged base from its header.
  await openWorkspace(page, PARENT);
  await page.getByRole("button", { name: "Archive", exact: true }).click();
  await expect(page.getByRole("img", { name: "Archived" })).toBeVisible({ timeout: 30_000 });
  await home(page);
  await settle(page, 1500);
  await expect(row(page, CHILD)).toBeVisible();
  await capture(page, {
    name: "99-pr-stack-sync-archived",
    title: "The archived base stays atop its stack",
    clip: { x: 0, y: 0, width: 300, height: 520 },
    expectations: [
      `${PARENT} stays in place, dimmed, with the archive icon instead of the branch icon`,
      `${CHILD} is still indented under it`,
    ],
  });

  // The archived row takes no click: the home page stays on screen.
  await row(page, PARENT).click({ force: true });
  await settle(page, 800);
  await expect(page.getByRole("tab", { name: "Code" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Workspace details" })).toHaveCount(0);
});
