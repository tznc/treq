// Home Changes on a checked-out branch: a branch committed and pushed
// outside treq, then switched to from the branch switcher's remote group,
// lists its commit's files under Committed, next to the working copy's.
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { fixture, git } from "../fixture.ts";
import { capture } from "./capture.ts";
import { home, mod, openTab, settle } from "./helpers.ts";

const BRANCH = "feat/outside-copy-id";
const COMMITTED = "copy-id.ts";
const DIRTY = "dirty.ts";

test("home changes list the checked-out branch's commits", async ({ page }) => {
  // Committed and pushed from another checkout, as on another machine.
  const elsewhere = join(mkdtempSync(join(tmpdir(), "qa-")), "wt");
  git("worktree", "add", "-q", "-b", BRANCH, elsewhere, "main");
  writeFileSync(join(elsewhere, COMMITTED), "export const copyFullId = true;\n");
  git("-C", elsewhere, "add", COMMITTED);
  git("-C", elsewhere, "commit", "-q", "-m", "feat: add in copy full ID");
  git("-C", elsewhere, "push", "-q", "origin", BRANCH);
  git("worktree", "remove", "--force", elsewhere);
  rmSync(elsewhere, { recursive: true, force: true });
  git("branch", "-D", BRANCH);
  git("fetch", "-q", "origin");

  await home(page);
  await page.keyboard.press(`${mod}+k`);
  await page.getByRole("textbox", { name: "Type a command or search…" }).fill("Switch branch");
  await page.getByRole("option", { name: "Switch branch" }).click();
  await page.getByPlaceholder("Search branches…").fill(BRANCH);
  await settle(page, 600);
  await page.keyboard.press("Enter");
  await expect(page.getByPlaceholder("Search branches…")).toHaveCount(0);
  await settle(page, 1500);

  writeFileSync(join(fixture().repo, DIRTY), "export const dirty = 1;\n");
  await openTab(page, "Changes");
  await settle(page, 2000);
  await expect(page.getByRole("group", { name: COMMITTED })).toBeVisible();
  await capture(page, {
    name: "34-01-home-branch-changes",
    title: `Home Changes on ${BRANCH}`,
    expectations: [
      `${DIRTY} is listed as an uncommitted change`,
      `${COMMITTED}, from the commit made outside treq, is listed under Committed`,
      "The committed-changes toggle is offered",
    ],
  });
});
