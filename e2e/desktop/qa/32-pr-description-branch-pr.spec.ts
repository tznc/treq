// A workspace made before its branch got a PR (as an agent's is) has no sync
// record, yet its card still says whether its text matches the PR's.
import { execFileSync } from "node:child_process";
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { fixture } from "../fixture.ts";
import { appEnv } from "../harness.ts";
import { capture } from "./capture.ts";
import { home, openWorkspace, ready, settle } from "./helpers.ts";

const BRANCH = "feat/keyvalues-cache";
const overrides = () => join(fixture().home, "fake-gh-prs.json");

/** Sets the workspace's description as an agent would, through the CLI. */
function describe(text: string): void {
  const f = fixture() as ReturnType<typeof fixture> & { bin: string };
  const run = (...args: string[]) =>
    execFileSync(appBinary, args, {
      cwd: f.repo,
      env: { ...appEnv(f), TREQ_APP_DATA_DIR: join(f.home, ".local/share/com.treq") },
      encoding: "utf8",
    });
  const ws = (JSON.parse(run("workspace", "list")) as { id: number; branch_name: string }[]).find(
    (w) => w.branch_name === BRANCH,
  );
  run("workspace", "update", "--workspace", String(ws!.id), "--value", text);
}

test.describe.configure({ mode: "serial" });
test.afterAll(() => rmSync(overrides(), { force: true }));

test("pr-description-branch-pr: out of sync, then synced", async ({ page }) => {
  test.setTimeout(180_000);
  await ready(page);
  // PR #401's title matches the workspace's; its body differs from the
  // description the agent wrote.
  writeFileSync(
    overrides(),
    JSON.stringify({ [BRANCH]: { title: BRANCH, body: "Caches keyvalues lookups for 60 s." } }),
  );
  describe("Adds a keyvalues cache.");
  await home(page);
  await settle(page, 25_000);
  await openWorkspace(page, BRANCH);

  const draft = page.getByText("Local draft, sent to PR #401 on your next push");
  await expect(draft).toBeVisible({ timeout: 30_000 });
  const sync = page.getByRole("button", { name: "Sync", exact: true });
  await expect(sync).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "32-pr-description-branch-pr-out-of-sync",
    title: "Workspace not opened from its PR, text differs",
    expectations: [
      "The About card has 'Local draft' and 'GitHub' tabs, and the description 'Adds a keyvalues cache.'",
      "Its footer reads 'Local draft, sent to PR #401 on your next push' with an amber 'Sync' button",
    ],
  });

  await sync.click();
  await page.getByText("Save GitHub version").click();
  const synced = page.getByText("Synced with PR #401");
  await expect(synced).toBeVisible({ timeout: 20_000 });
  await expect(page.getByText("Adds a keyvalues cache.")).toBeHidden();
  await settle(page);
  await capture(page, {
    name: "32-pr-description-branch-pr-synced",
    title: "After taking GitHub's version",
    expectations: [
      "The description reads 'Caches keyvalues lookups for 60 s.'",
      "The footer shows a green check and 'Synced with PR #401'; no Sync button",
    ],
  });

  // GitHub changes the body; the footer's Sync reads it now instead of
  // waiting for the next poll.
  writeFileSync(
    overrides(),
    JSON.stringify({ [BRANCH]: { title: BRANCH, body: "Caches keyvalues lookups for 5 min." } }),
  );
  await page.getByRole("button", { name: "Sync", exact: true }).click();
  await expect(synced).toBeVisible({ timeout: 20_000 });
  await expect(page.getByText("Save GitHub version")).toBeHidden();
  await settle(page);
  await capture(page, {
    name: "32-pr-description-branch-pr-resynced",
    title: "Footer Sync picks up a PR edit",
    expectations: [
      "The description reads 'Caches keyvalues lookups for 5 min.'",
      "The footer shows a green check, 'Synced with PR #401' and a plain 'Sync' text button at its right",
    ],
  });
});
