// The GitHub view when the remote still names a repository GitHub has
// renamed: search does not follow renames, so the view warns and offers to
// point the remote at the new name.
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { ready, settle } from "./helpers.ts";

const renamed = () => join(fixture().home, "fake-gh-renamed");

test.afterAll(() => rmSync(renamed(), { force: true }));

test("github-renamed-repo: updates the remote on click", async ({ page }) => {
  writeFileSync(renamed(), "lorem-ipsum/event-stream\n");
  await ready(page);
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  const alert = page.getByRole("alert", { name: "Repository renamed to lorem-ipsum/event-stream" });
  await expect(alert).toBeVisible();
  await settle(page, 1500);
  await capture(page, {
    name: "33-github-renamed-repo-01-warning",
    title: "GitHub view: remote names a renamed repository",
    expectations: [
      "Amber warning under the repo name: 'Repository renamed to lorem-ipsum/event-stream'",
      "Message names the origin remote and the new URL …/lorem-ipsum/event-stream.git, unclipped",
      "'Update remote' outline button bottom-right of the alert; tabs and list below laid out normally",
    ],
  });
  await page.getByRole("button", { name: "Update remote" }).click();
  await expect(alert).toBeHidden();
  await expect(page.getByRole("button", { name: "Repository: lorem-ipsum/event-stream" })).toBeVisible();
  await settle(page, 1500);
  await capture(page, {
    name: "33-github-renamed-repo-02-updated",
    title: "GitHub view: after Update remote",
    expectations: [
      "No alert; the header names lorem-ipsum/event-stream",
      "Issues list loaded as before, starting right under the filters",
    ],
  });
});
