// Syncing a branch whose commits hold jj conflicts asks before pushing: Git
// can't hold a jj conflict, so the confirmed push rewrites them to <<<<<<<
// markers first. The seed's stacked child conflicts after its rebase; this
// puts its base on origin so Sync has something to push.
import { execFileSync } from "node:child_process";
import { DatabaseSync } from "node:sqlite";
import { dirname, join } from "node:path";
import { expect, test } from "@playwright/test";
import { fixture, git } from "../fixture.ts";
import { MARKETING } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

const FILE = "packages/web/src/pages/Home.tsx";

test("push-conflict-markers: Sync asks, then pushes Git markers", async ({ page }) => {
  const { repo, home } = fixture();
  const origin = join(dirname(repo), "origin.git");
  await openWorkspace(page, MARKETING);
  await openTab(page, "Commits");
  // The stacked child's rebase has left jj conflicts.
  await expect(page.getByRole("button", { name: "Resolve conflicts…" })).toBeVisible({ timeout: 30_000 });

  // The branch on origin at main, as an earlier push would leave it.
  git("push", "-q", "origin", `main:refs/heads/${MARKETING}`);
  execFileSync("jj", ["-R", repo, "git", "fetch"], { env: { ...process.env, HOME: home } });
  const db = new DatabaseSync(join(repo, ".treq", "local.db"));
  db.prepare("UPDATE workspaces SET not_on_remote = 0 WHERE branch_name = ?").run(MARKETING);
  db.close();
  await openWorkspace(page, MARKETING);
  await settle(page, 2000);

  await page.getByRole("button", { name: /^Sync with remote/ }).click();
  const question = page.getByRole("dialog", { name: "Push conflicts as Git markers?", exact: true });
  await expect(question).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId("confirm-confirm")).toHaveAccessibleName("Push with markers");
  await settle(page, 400);
  await capture(page, {
    name: "52-01-push-conflicts-question",
    title: "Sync refused for jj conflicts asks first",
    expectations: [
      "A dialog titled 'Push conflicts as Git markers?' sits over the workspace",
      "Its message says the commits have jj conflicts and will be rewritten to Git conflict markers, with no word broken across lines",
      "Buttons read Cancel and 'Push with markers'",
    ],
  });

  await page.getByRole("button", { name: "Push with markers" }).click();
  await expect(question).toHaveCount(0);
  const pushedFile = () => {
    try {
      return git("--git-dir", origin, "show", `refs/heads/${MARKETING}:${FILE}`);
    } catch {
      return "";
    }
  };
  await expect.poll(pushedFile, { timeout: 30_000 }).toContain("<<<<<<<");
  const tree = git("--git-dir", origin, "ls-tree", "-r", "--name-only", `refs/heads/${MARKETING}`);
  expect(tree).not.toContain(".jjconflict");
  // Git markers still count as a conflict.
  await expect(page.getByRole("button", { name: "Resolve conflicts…" })).toBeVisible({ timeout: 30_000 });
  await settle(page, 300);
  await capture(page, {
    name: "52-02-pushed-with-markers",
    title: "After Push with markers",
    screen: true,
    rest: false,
    expectations: [
      "The dialog has closed and a warning toast reads 'Pushed with conflict markers'",
      "'feat: wire event feed on the home page' still carries the Conflict badge, now from Git markers",
      "The conflict alert with 'Resolve conflicts…' is still shown",
    ],
  });
});
