// A file both committed and dirty shows one diff from the fork point while
// Committed shows. Its hunks with no uncommitted change carry a "Committed"
// label. With Committed hidden it shows the working copy's diff: only the
// new changes, even where they share a hunk with committed ones.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { fixture, git } from "../fixture.ts";
import { appEnv } from "../harness.ts";
import { writeInWorkspace } from "../landing/seed.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, settle } from "./helpers.ts";

const BRANCH = "feat/committed-hunks";
const FILE = "packages/api/src/routes.ts";
// Committed only, so the Committed group and its Hide toggle show.
const NOTES = "packages/api/NOTES.md";

const lines = (edit: (n: number) => string) =>
  Array.from({ length: 60 }, (_, i) => edit(i + 1)).join("\n") + "\n";
const route = (n: number, v = 1) => `export const route${n} = "/v${v}/route-${n}";`;
const MAIN = lines((n) => route(n));
// Committed: line 10 moves to v2 and gains a comment.
const COMMITTED = lines((n) => (n === 10 ? `${route(10, 2)}\n// v2 from here` : route(n)));
// Uncommitted on top: lines 12 (next to the committed 10) and 40 move to v2 too.
const DIRTY = lines((n) =>
  n === 10
    ? `${route(10, 2)}\n// v2 from here`
    : n === 12 || n === 40
      ? route(n, 2)
      : route(n),
);

test("committed hunks: labelled, and left out while Committed is hidden", async ({ page }) => {
  const f = fixture();
  const treq = (...args: string[]) =>
    execFileSync(appBinary, args, {
      cwd: f.repo,
      env: {
        ...appEnv({ ...f, bin: join(f.root, "bin") }),
        TREQ_APP_DATA_DIR: join(f.home, ".local/share/com.treq"),
      },
      stdio: "pipe",
    });
  mkdirSync(dirname(join(f.repo, FILE)), { recursive: true });
  writeFileSync(join(f.repo, FILE), MAIN);
  git("add", FILE);
  git("commit", "-m", "feat: list routes");
  treq("add", BRANCH, "--exact-branch");
  writeInWorkspace(f.repo, BRANCH, FILE, COMMITTED);
  writeInWorkspace(f.repo, BRANCH, NOTES, "Routes move to v2.\n");
  treq("commit", BRANCH, "-m", "feat: route 10 on v2");
  writeInWorkspace(f.repo, BRANCH, FILE, DIRTY);

  await openWorkspace(page, BRANCH);
  await openTab(page, "Changes");
  await settle(page, 1500);
  // Line 10 (committed) and 12 (new) share the first hunk: it is not all committed.
  await expect(page.getByTestId(`committed-hunk-${FILE}-0`)).toHaveCount(0);
  await expect(page.getByText('export const route10 = "/v2/route-10";').first()).toBeVisible();
  await capture(page, {
    name: "25-committed-hunks-01-shown",
    title: "routes.ts, committed and dirty, with Committed shown",
    expectations: [
      "The first hunk adds route10 on v2, the '// v2 from here' comment and route12 on v2, all highlighted as added",
      "The second hunk (line 40) shows route40 moving to v2",
      "The Committed group lists NOTES.md and routes.ts",
    ],
  });

  await page.getByRole("checkbox", { name: "Hide" }).click();
  await settle(page, 1500);
  await expect(page.getByText("// v2 from here").first()).toBeVisible();
  await capture(page, {
    name: "25-committed-hunks-02-hidden",
    title: "The same file with Committed hidden: new changes only",
    expectations: [
      "The first hunk highlights only route12 moving to v2; route10 on v2 and the comment are plain context",
      "The second hunk (line 40) shows route40 moving to v2 as before",
      "No 'Committed' badge or Show committed hunk chevron appears",
    ],
  });
});
