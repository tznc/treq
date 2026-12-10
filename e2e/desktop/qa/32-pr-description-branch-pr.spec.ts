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

/** Long enough to wrap across the card, as an agent's descriptions do. */
const LOCAL =
  "Adds a keyvalues cache in front of the lookup service so repeated reads within a request are served from memory, with misses falling through to the service and a counter for the hit rate exposed on /metrics for the dashboards.";

test("pr-description-branch-pr: out of sync, then synced", async ({ page }) => {
  test.setTimeout(180_000);
  await ready(page);
  // PR #401's title matches the workspace's; its body differs from the
  // description the agent wrote.
  writeFileSync(
    overrides(),
    JSON.stringify({ [BRANCH]: { title: BRANCH, body: "Caches keyvalues lookups for 60 s." } }),
  );
  describe(LOCAL);
  await home(page);
  await settle(page, 25_000);
  await openWorkspace(page, BRANCH);

  const draft = page.getByText("Not synced with PR #401");
  await expect(draft).toBeVisible({ timeout: 30_000 });
  const pip = page.getByRole("img", { name: "Local draft, sent to PR #401 on your next push" });
  await expect(pip).toBeVisible();
  await expect(page.getByRole("button", { name: "Sync", exact: true })).toBeHidden();
  const more = page.getByRole("button", { name: "More description actions" });
  await expect(more).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "32-pr-description-branch-pr-out-of-sync",
    title: "Text differs from the PR: status in the header",
    expectations: [
      "One header row: 'Local draft' (with a small yellow pip) and 'GitHub' tabs on the left; 'Not synced with PR #401', the edit pencil, then ⋮ at the right; a divider under it",
      "Under it, the long description wraps across the full card width with no button over its text",
    ],
  });

  await pip.hover();
  await settle(page, 1500);
  await capture(page, {
    name: "32-pr-description-branch-pr-pip-tooltip",
    title: "The Local draft tab's pip explains the draft",
    screen: true,
    rest: false,
    expectations: [
      "A tooltip reading 'Local draft, sent to PR #401 on your next push' shows by the yellow pip on the Local draft tab",
    ],
  });

  await more.click();
  await expect(page.getByText("Save GitHub version")).toBeVisible();
  await settle(page, 500);
  await capture(page, {
    name: "32-pr-description-branch-pr-menu",
    title: "The ⋮ menu while out of sync",
    expectations: [
      "A menu under the ⋮ button lists 'Sync with GitHub', 'Save local version' and 'Save GitHub version', each with a one-line description",
    ],
  });
  await page.getByText("Save GitHub version").click();
  const synced = page.getByText("Synced with PR #401");
  await expect(synced).toBeVisible({ timeout: 20_000 });
  await expect(page.getByText(LOCAL)).toBeHidden();

  // GitHub changes the body; Sync with GitHub reads it now instead of
  // waiting for the next poll.
  writeFileSync(
    overrides(),
    JSON.stringify({ [BRANCH]: { title: BRANCH, body: "Caches keyvalues lookups for 5 min." } }),
  );
  await more.click();
  await expect(page.getByText("Save GitHub version")).toBeHidden();
  await page.getByText("Sync with GitHub").click();
  await expect(synced).toBeVisible({ timeout: 20_000 });
  await settle(page, 1500);
  await capture(page, {
    name: "32-pr-description-branch-pr-resynced",
    title: "Synced, after Sync with GitHub picked up a PR edit",
    expectations: [
      "The header row shows, at its right, a green check and 'Synced with PR #401', the pencil, then ⋮; no tabs",
      "The description under it reads 'Caches keyvalues lookups for 5 min.'",
    ],
  });
});
