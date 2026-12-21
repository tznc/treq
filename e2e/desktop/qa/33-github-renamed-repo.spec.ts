// The GitHub view when the remote still names a repository GitHub has
// renamed: search does not follow renames, so the view warns and offers the
// `git remote set-url` fix.
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { ready, settle } from "./helpers.ts";

const renamed = () => join(fixture().home, "fake-gh-renamed");

test.afterAll(() => rmSync(renamed(), { force: true }));

test("github-renamed-repo: warns with the set-url fix", async ({ page }) => {
  writeFileSync(renamed(), "lorem-ipsum/event-stream\n");
  await ready(page);
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  const alert = page.getByRole("alert", { name: "Repository renamed to lorem-ipsum/event-stream" });
  await expect(alert).toBeVisible();
  await expect(page.getByRole("button", { name: "Copy command" })).toBeVisible();
  await settle(page, 1500);
  await capture(page, {
    name: "33-github-renamed-repo",
    title: "GitHub view: remote names a renamed repository",
    expectations: [
      "Amber warning under the repo name: 'Repository renamed to lorem-ipsum/event-stream'",
      "Message names the origin remote and the full `git remote set-url origin …event-stream.git` command, unclipped",
      "'Copy command' outline button bottom-right of the alert; the tabs and list below are laid out normally",
    ],
  });
  await page.getByRole("button", { name: "Copy command" }).click();
});
