// An agent header's workspace label: the name goes to that workspace, the
// `+N -N` counts are part of the same target.
import { expect, type Page, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, row, settle } from "./helpers.ts";

const BRANCH = "feat/keyvalues-cache";
const OTHER = "feat/alerting-logs";

test.describe.configure({ mode: "serial" });

const selectedRow = (page: Page, branch: string) =>
  page.getByRole("button", { name: branch, exact: true, selected: true });

test("terminal label: name and diff counts navigate", async ({ page }) => {
  await openWorkspace(page, OTHER);
  await row(page, OTHER).hover();
  await row(page, OTHER).getByRole("button", { name: "Start agent" }).click();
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
    .getByRole("button", { name: `Go to ${OTHER}`, exact: true });
  await label.click({ position: { x: 8, y: 6 } });
  await expect(selectedRow(page, OTHER)).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "21-terminal-label-02-name-click",
    title: "After clicking the label name",
    expectations: ["OTHER is selected in the sidebar and its header shows OTHER", "The agent label now shows +N -N counts"],
  });

  // The counts are part of the label: clicking them goes to the workspace too.
  await openWorkspace(page, BRANCH);
  await openWorkspace(page, OTHER);
  await openTab(page, "Commits");
  await expect(page.getByRole("button", { name: "Open changes" })).toHaveCount(0);
  const whole = page.getByRole("button", { name: `Go to ${OTHER}`, exact: true });
  const box = await whole.boundingBox();
  if (!box) throw new Error("label has no box");
  await whole.click({ position: { x: box.width - 4, y: box.height / 2 } });
  await expect(selectedRow(page, OTHER)).toBeVisible();
  await expect(page.getByRole("tab", { name: "Commits", selected: true })).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "21-terminal-label-03-counts-click",
    title: "After clicking the +N -N counts",
    expectations: ["OTHER is selected in the sidebar", "No separate Open changes control; the label is one target"],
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
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  await expect(page.getByRole("button", { name: "GitHub", selected: true })).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "21-terminal-label-04-github-before",
    title: "On the GitHub page, with OTHER's agent in the pane",
    expectations: ["The GitHub page shows", "The agent header shows OTHER's workspace label"],
  });
  await page
    .getByRole("group", { name: "Claude 1 terminal" })
    .getByRole("button", { name: `Go to ${OTHER}`, exact: true })
    .click({ position: { x: 8, y: 6 } });
  await expect(page.getByRole("button", { name: "GitHub", selected: true })).toHaveCount(0);
  await expect(selectedRow(page, OTHER)).toBeVisible();
  await settle(page);
  await capture(page, {
    name: "21-terminal-label-05-github-after",
    title: "After clicking the label from the GitHub page",
    expectations: ["The workspace view for OTHER shows, not GitHub", "OTHER is selected in the sidebar"],
  });
});
