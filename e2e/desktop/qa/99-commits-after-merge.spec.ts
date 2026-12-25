// The Commits tab keeps a workspace's own commits after its PR is squash
// merged on GitHub and GitHub deletes the branch: the PR branch is pushed,
// squashed onto origin's main and deleted there, then treq fetches.
// Runs late: it lands the cache workspace for the rest of the run.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { fixture } from "../fixture.ts";
import { appEnv, gitIn } from "../harness.ts";
import { CACHE } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, ready, settle } from "./helpers.ts";

const OWN = ["feat: keyvalues cache", "test cache misses"];

test("commits after merge: a merged branch keeps its commits", async ({ page }) => {
  const f = fixture();
  const origin = join(dirname(f.repo), "origin.git");
  const git = (...args: string[]) => gitIn(origin, f.home, ...args);
  const treq = (...args: string[]) =>
    execFileSync(appBinary, args, {
      cwd: f.repo,
      env: {
        ...appEnv({ ...f, bin: join(f.root, "bin") }),
        TREQ_APP_DATA_DIR: join(f.home, ".local/share/com.treq"),
      },
      stdio: "pipe",
    });
  const db = new DatabaseSync(join(f.repo, ".treq", "local.db"));
  const { id } = db.prepare("SELECT id FROM workspaces WHERE branch_name = ?").get(CACHE) as { id: number };
  db.close();
  treq("git", "push", "--repo", f.repo, "--workspace", String(id), "--idempotency-key", "qa-push");

  await ready(page);
  await openWorkspace(page, CACHE);
  await openTab(page, "Commits");
  await settle(page, 2000);
  const own = (name: string) => page.getByRole("button", { name, exact: true });
  await capture(page, {
    name: "99-01-commits-before-merge",
    title: "Commits tab while the PR is open",
    expectations: [
      "The workspace's two commits, 'test cache misses' and 'feat: keyvalues cache', are listed above 'On main (read-only)'",
    ],
  });

  // GitHub's "Squash and merge", then "Delete branch".
  const branch = `refs/heads/${CACHE}`;
  const squash = git(
    "commit-tree",
    `${branch}^{tree}`,
    "-p",
    "refs/heads/main",
    "-m",
    "feat: keyvalues cache (#401)",
  ).trim();
  git("update-ref", "refs/heads/main", squash);
  git("update-ref", "-d", branch);
  writeFileSync(join(f.home, "fake-gh-prs.json"), JSON.stringify({ [CACHE]: { state: "MERGED" } }));

  treq("git", "fetch", "--repo", f.repo);
  await openTab(page, "Code");
  await openTab(page, "Commits");
  await settle(page, 4000);
  await capture(page, {
    name: "99-02-commits-after-merge",
    title: "Commits tab after the PR is squash merged and its branch deleted",
    expectations: [
      "The same two commits are still listed above 'On main (read-only)'",
      "'There are no commits within this workspace branch yet.' does not show",
      "The squash commit 'feat: keyvalues cache (#401)' is the newest commit under 'On main (read-only)'",
    ],
  });
  await expect(page.getByText("There are no commits within this workspace branch yet.")).toHaveCount(0);
  for (const name of OWN) await expect(own(name).last()).toBeVisible();
});
