// Right-clicking a draft PR's pill in the workspace header offers "Mark ready
// for review" above "Close pull request"; picking it runs `gh pr ready` and
// the pill turns Open. feat/keyvalues-cache has PR #401, made a draft here.
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { focusMain, menuBox, openWorkspace, ready, settle } from "./helpers.ts";

const edits = () => join(fixture().root, "gh-pr-edits.json");

test.afterAll(() => rmSync(edits(), { force: true }));

test("ready-pr: the PR pill's menu marks a draft ready", async ({ page }) => {
  test.setTimeout(120_000);
  await ready(page);
  writeFileSync(edits(), JSON.stringify({ 401: { isDraft: true } }));
  await openWorkspace(page, "feat/keyvalues-cache");
  const draft = page.getByRole("button", { name: "View PR (#401, draft)" });
  await expect(draft).toBeVisible({ timeout: 60_000 });
  await draft.click({ button: "right" });
  await settle(page, 900);
  focusMain();
  if (!(await menuBox(page))) throw new Error("no context menu");
  await capture(page, {
    name: "34-ready-pr-01-menu",
    title: "Right-click on a draft PR's pill",
    screen: true,
    rest: false,
    expectations: [
      "Below the copy links and a separator, 'Mark ready for review' with a PR icon sits above a red 'Close pull request'",
    ],
  });
  await page.getByRole("menuitem", { name: "Mark ready for review" }).click();
  await expect(page.getByRole("button", { name: "View PR (#401, open)" })).toBeVisible({
    timeout: 5_000,
  });
  const calls = readFileSync(join(fixture().root, "gh-calls.log"), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line) as string[])
    .filter((args) => args[0] === "pr" && args[1] === "ready");
  expect(calls).toEqual([["pr", "ready", "401", "--repo", "lorem-ipsum/event-bus"]]);
  await settle(page, 300);
  await capture(page, {
    name: "34-ready-pr-02-open",
    title: "After Mark ready for review",
    screen: true,
    rest: false,
    expectations: [
      "A 'Pull request ready for review' toast names #401",
      "The PR pill reads Open in green with the PR icon",
    ],
  });
});
