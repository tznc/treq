// The home header compares the home branch with the repository's default
// branch, read from origin/HEAD, not with a hardcoded "main". This moves the
// demo repository's default to master: on master the header shows no
// target, and on a feature branch it targets master and offers the rebase
// onto it.
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, row, settle, xPointer } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

const FEATURE = "feat/home-qa";

/** The running QA app's demo repository. */
function repoDir(): string {
  const roots = readdirSync(tmpdir())
    .filter((d) => d.startsWith("treq-qa-"))
    .map((d) => join(tmpdir(), d))
    .filter((d) => statSync(join(d, "qa-extra.json"), { throwIfNoEntry: false })?.isFile() ?? false)
    .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  const root = roots[0];
  if (!root) throw new Error("no QA fixture");
  return JSON.parse(readFileSync(join(root, "qa-extra.json"), "utf8")).repo;
}

function git(repo: string, ...args: string[]): void {
  // The fixture's HOME rewrites origin's GitHub URL to its local bare repo.
  const env = { ...process.env, HOME: join(dirname(repoDir()), "home") };
  execFileSync("git", ["-C", repo, ...args], { stdio: "ignore", env });
}

/** Shows the home row, named by the branch the home checkout is on. */
async function showHome(page: Page, branch: string): Promise<void> {
  await expect(row(page, branch).first()).toBeVisible({ timeout: 30_000 });
  await row(page, branch).first().click();
  await expect(page.getByRole("tab", { name: "Code" })).toBeVisible();
  await settle(page, 2500);
}

type Page = import("@playwright/test").Page;

/** The window is up with the demo repository's home row. `ready` waits for
 * a workspace row by branch, which rows no longer use as their name. */
async function up(page: Page): Promise<void> {
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await expect(page.getByRole("button", { name: /^Command palette/ })).toBeVisible({
    timeout: 60_000,
  });
  await expect(row(page, "main").first()).toBeVisible({ timeout: 60_000 });
}

test("home-default-branch: master is the default, home on master", async ({ page }) => {
  await up(page);
  const repo = repoDir();
  const origin = join(dirname(repo), "origin.git");
  // origin's default becomes master, as on a repository created before main.
  git(repo, "branch", "master", "main");
  git(repo, "push", "-q", "origin", "master");
  git(origin, "symbolic-ref", "HEAD", "refs/heads/master");
  git(repo, "remote", "set-head", "origin", "master");
  git(repo, "checkout", "-q", "master");
  execFileSync("jj", ["-R", repo, "git", "import"], { stdio: "ignore" });
  await showHome(page, "master");
  await expect.soft(page.getByRole("button", { name: "Rebase", exact: true })).toHaveCount(0);
  await capture(page, {
    name: "36-home-default-branch-on-master",
    title: "Home on master, the default branch",
    expectations: [
      "The header shows 'master' after the branch icon and no '→' target after it",
      "No 'main' appears next to the header's branch; there is no Rebase button",
    ],
  });
});

test("home-default-branch: home on a feature branch targets master", async ({ page }) => {
  await up(page);
  const repo = repoDir();
  git(repo, "checkout", "-q", "-b", FEATURE, "master");
  // master moves on, so the feature branch is a commit behind it.
  git(repo, "checkout", "-q", "master");
  writeFileSync(join(repo, "CHANGELOG.md"), "# Changelog\n\n- Default branch is master.\n");
  git(repo, "add", "CHANGELOG.md");
  git(repo, "commit", "-q", "-m", "docs: start a changelog");
  git(repo, "push", "-q", "origin", "master");
  git(repo, "checkout", "-q", FEATURE);
  execFileSync("jj", ["-R", repo, "git", "import"], { stdio: "ignore" });
  await showHome(page, FEATURE);
  const rebase = page.getByRole("button", { name: "Rebase", exact: true });
  await expect(rebase).toBeVisible({ timeout: 30_000 });
  await capture(page, {
    name: "36-home-default-branch-feature",
    title: "Home on a feature branch",
    expectations: [
      `The header reads '${FEATURE} → master', not '→ main'`,
      "A Rebase button follows the target",
    ],
  });
  const box = await rebase.boundingBox();
  if (!box) throw new Error("no Rebase button");
  focusMain();
  await xPointer(page, box.x + box.width / 2, box.y + box.height / 2);
  await settle(page, 1200);
  await capture(page, {
    name: "36-home-default-branch-rebase-tooltip",
    title: "The home rebase tooltip",
    screen: true,
    rest: false,
    expectations: [`The tooltip reads 'Rebase ${FEATURE} onto master (…)'`],
    issue: "The count includes the history shared with master, not only the commit the branch is behind",
  });
});
