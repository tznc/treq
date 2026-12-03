// Right-clicking the workspace header's PR pill offers "Close pull request"
// while the PR is open; picking it closes the PR on GitHub and toasts.
// feat/keyvalues-cache has open PR #401; the fake gh remembers the close.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { focusMain, openWorkspace, popupBox, ready, settle, xPointer } from "./helpers.ts";

/** The `gh pr close` calls the app made. */
function prCloses(): string[][] {
  return readFileSync(join(fixture().root, "gh-calls.log"), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line) as string[])
    .filter((args) => args[0] === "pr" && args[1] === "close");
}

test("close-pr: the PR pill's menu closes the PR", async ({ page }) => {
  await ready(page);
  await openWorkspace(page, "feat/keyvalues-cache");
  await settle(page, 1500);
  await page.getByRole("button", { name: /^View PR / }).first().click({ button: "right" });
  await settle(page, 900);
  focusMain();
  const menu = popupBox();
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
  // The last row, above the menu's 4px padding, 1px border and 8px of shadow room.
  await xPointer(page, menu.x + menu.w / 2, menu.y + menu.h - 29, 1);
  await expect.poll(() => prCloses().length, { timeout: 10_000 }).toBe(1);
  expect(prCloses()[0]).toEqual(["pr", "close", "401", "--repo", "lorem-ipsum/event-bus"]);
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
});
