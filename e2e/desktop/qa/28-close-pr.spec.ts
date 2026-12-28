// Right-clicking the workspace header's PR pill offers "Close pull request"
// while the PR is open and "Reopen pull request" once it is closed; picking
// one runs it on GitHub and toasts.
// feat/keyvalues-cache has open PR #401; the fake gh remembers its state.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { focusMain, menuBox, openWorkspace, ready, settle } from "./helpers.ts";

/** The `gh pr <command>` calls the app made. */
function prCalls(command: "close" | "reopen"): string[][] {
  return readFileSync(join(fixture().root, "gh-calls.log"), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line) as string[])
    .filter((args) => args[0] === "pr" && args[1] === command);
}

test("close-pr: the PR pill's menu closes and reopens the PR", async ({ page }) => {
  await ready(page);
  await openWorkspace(page, "feat/keyvalues-cache");
  await settle(page, 1500);
  await page.getByRole("button", { name: /^View PR / }).first().click({ button: "right" });
  await settle(page, 900);
  focusMain();
  const menu = await menuBox(page);
  if (!menu) throw new Error("no context menu");
  await capture(page, {
    name: "28-close-pr-01-menu",
    title: "Right-click on an open PR's pill",
    screen: true,
    rest: false,
    expectations: [
      "The menu lists Copy GitHub link and Copy Treq link, a separator, then a red 'Close pull request' with a closed-PR icon",
    ],
  });
  await page.getByRole("menuitem", { name: "Close pull request" }).click();
  await expect.poll(() => prCalls("close").length, { timeout: 10_000 }).toBe(1);
  expect(prCalls("close")[0]).toEqual(["pr", "close", "401", "--repo", "lorem-ipsum/event-bus"]);
  // The pill turns Closed at once, not at the next PR poll.
  await expect(page.getByRole("button", { name: "View PR (#401, closed)" })).toBeVisible({
    timeout: 5_000,
  });
  await settle(page, 300);
  await capture(page, {
    name: "28-close-pr-02-closed",
    title: "After Close pull request",
    screen: true,
    rest: false,
    expectations: [
      "The menu is gone and a 'Pull request closed' toast names #401",
      "The PR pill reads Closed in red with the closed-PR icon",
    ],
  });

  await page.getByRole("button", { name: /^View PR / }).first().click({ button: "right" });
  await settle(page, 900);
  focusMain();
  if (!(await menuBox(page))) throw new Error("no context menu");
  await capture(page, {
    name: "28-close-pr-03-reopen-menu",
    title: "Right-click on a closed PR's pill",
    screen: true,
    rest: false,
    expectations: [
      "The menu lists Copy GitHub link and Copy Treq link, a separator, then 'Reopen pull request' with a PR icon, not red",
    ],
  });
  await page.getByRole("menuitem", { name: "Reopen pull request" }).click();
  await expect.poll(() => prCalls("reopen").length, { timeout: 10_000 }).toBe(1);
  expect(prCalls("reopen")[0]).toEqual(["pr", "reopen", "401", "--repo", "lorem-ipsum/event-bus"]);
  await expect(page.getByRole("button", { name: "View PR (#401, open)" })).toBeVisible({
    timeout: 5_000,
  });
  await settle(page, 300);
  await capture(page, {
    name: "28-close-pr-04-reopened",
    title: "After Reopen pull request",
    screen: true,
    rest: false,
    expectations: [
      "The menu is gone and a 'Pull request reopened' toast names #401",
      "The PR pill reads Open in green with the PR icon",
    ],
  });
});
