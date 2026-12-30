// An agent header's workspace label: the name goes to that workspace, the
// `+N -N` counts go to its Changes tab.
import { expect, type Page, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, pickFromMenu, row, settle, title } from "./helpers.ts";

const BRANCH = "feat/keyvalues-cache";
const OTHER = "feat/alerting-logs";

test.describe.configure({ mode: "serial" });

const selectedRow = (page: Page, branch: string) =>
  page.getByRole("button", { name: title(branch), exact: true, selected: true }).first();

test("terminal label: name and diff counts navigate", async ({ page }) => {
  await openWorkspace(page, OTHER);
  await row(page, OTHER).hover();
  await pickFromMenu(page, row(page, OTHER), "Start agent");
  await settle(page, 3000);
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await capture(page, {
    name: "21-terminal-label-01-before",
    title: "On BRANCH's Commits, with OTHER's agent in the pane",
    expectations: ["The agent header shows OTHER's workspace label with its +N -N counts"],
  });

  const label = page
    .getByRole("group", { name: "Claude 1 terminal" })
    .getByRole("button", { name: `Go to ${title(OTHER)}`, exact: true });
  await label.click({ position: { x: 8, y: 6 } });
  await expect(selectedRow(page, OTHER)).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "21-terminal-label-02-name-click",
    title: "After clicking the label name",
    expectations: ["OTHER is selected in the sidebar and its header shows OTHER", "The agent label now shows +N -N counts"],
  });

  // The counts show only for the workspace on screen.
  await page.getByRole("button", { name: "Open changes" }).first().click();
  await expect(selectedRow(page, OTHER)).toBeVisible();
  await expect(page.getByRole("tab", { name: "Changes", selected: true })).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "21-terminal-label-03-counts-click",
    title: "After clicking the +N -N counts",
    expectations: ["OTHER is selected in the sidebar", "The Changes tab is selected"],
  });
});

test("terminal label: navigates from another page", async ({ page }) => {
  await openWorkspace(page, OTHER);
  const agent = page.getByRole("group", { name: "Claude 1 terminal" });
  if ((await agent.count()) === 0) {
    await row(page, OTHER).hover();
    await row(page, OTHER).getByRole("button", { name: "Start agent" }).click();
    await settle(page, 3000);
  }
  const github = page.getByRole("button", { name: "GitHub", exact: true });
  const onGithub = page.getByRole("button", { name: "GitHub", selected: true });

  await github.click();
  await expect(onGithub).toBeVisible();
  await agent.getByRole("button", { name: `Go to ${OTHER}`, exact: true }).click({ position: { x: 8, y: 6 } });
  await expect(onGithub).toHaveCount(0);
  await expect(selectedRow(page, OTHER)).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "21-terminal-label-04-name-from-github",
    title: "After clicking the label name on the GitHub page",
    expectations: ["OTHER's workspace view shows, not GitHub", "OTHER is selected in the sidebar"],
  });

  await github.click();
  await expect(onGithub).toBeVisible();
  await agent.getByRole("button", { name: "Open changes" }).click();
  await expect(onGithub).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "Changes", selected: true })).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "21-terminal-label-05-counts-from-github",
    title: "After clicking the +N -N counts on the GitHub page",
    expectations: ["OTHER's Changes tab is selected", "The GitHub page is gone"],
  });
});
