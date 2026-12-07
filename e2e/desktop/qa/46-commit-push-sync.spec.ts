// "Commit and push" spins the header's Sync while the push runs. A
// pre-receive hook on the seed's bare origin sleeps, holding the push in
// flight for the capture.
import { execFileSync } from "node:child_process";
import { chmodSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, openTab, settle } from "./helpers.ts";

const BRANCH = "feat/alerting-logs";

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

/** Makes the seed's bare origin (beside the repository) take `seconds` per push. */
function slowOrigin(repo: string, seconds: number): string {
  const origin = join(dirname(repo), "origin.git");
  const hook = join(origin, "hooks", "pre-receive");
  writeFileSync(hook, `#!/bin/sh\ncat >/dev/null\nsleep ${seconds}\n`);
  chmodSync(hook, 0o755);
  return origin;
}

test("commit-push-sync: Sync spins while Commit and push pushes", async ({ page }) => {
  const origin = slowOrigin(repoDir(), 8);
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  // Sidebar rows are named by the workspace's title.
  const row = page.getByRole("button", { name: "feat: alerting logs", exact: true });
  await expect(row).toBeVisible({ timeout: 60_000 });
  await row.click();
  await settle(page, 800);
  await openTab(page, "Changes");
  await page.getByRole("textbox", { name: "Message" }).fill("feat: add alert levels");
  await settle(page, 500);
  await page.getByRole("button", { name: "More commit options" }).click();
  await page.getByRole("menuitem", { name: "Commit and push" }).click();
  // The commit lands, then the header pushes into the slow origin.
  await settle(page, 2500);
  const sync = page.getByRole("button", { name: /^Sync with remote/ });
  await expect(sync).toBeDisabled();
  await capture(page, {
    name: "46-commit-push-sync-spinning",
    title: "Header while Commit and push pushes",
    expectations: [
      "The header's Sync button shows its refresh icon mid-spin, greyed as disabled",
      "The commit box is empty and enabled again: the commit landed",
    ],
  });
  await expect(sync).toBeEnabled({ timeout: 20_000 });
  const pushed = execFileSync("git", ["-C", origin, "branch", "--list", BRANCH]).toString();
  expect(pushed).toContain(BRANCH);
  await settle(page, 800);
  await capture(page, {
    name: "46-commit-push-sync-done",
    title: "Header after the push",
    expectations: ["The Sync button is enabled and still"],
  });
});
