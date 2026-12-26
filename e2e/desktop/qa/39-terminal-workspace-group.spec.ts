// A new terminal joins its workspace's terminals in the row, instead of
// landing at the end after another workspace's.
import { expect, type Page, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { openWorkspace, pickFromMenu, row, settle } from "./helpers.ts";

const A = "feat/empty-event-message";
const B = "feat/keyvalues-cache";

async function startAgent(page: Page, branch: string): Promise<void> {
  await row(page, branch).hover();
  await pickFromMenu(page, row(page, branch), "Start agent");
  await settle(page, 3000);
}

/** The named agent columns, left to right. */
async function order(page: Page, names: string[]): Promise<string[]> {
  const placed = [];
  for (const name of names) {
    const box = await page.getByRole("group", { name: `${name} terminal` }).boundingBox();
    placed.push({ name, x: box?.x ?? Number.NaN });
  }
  return placed.sort((a, b) => a.x - b.x).map((c) => c.name);
}

test("terminal workspace group: a new agent joins its workspace's agents", async ({ page }) => {
  await openWorkspace(page, A);
  await startAgent(page, A);
  await row(page, B).click();
  await settle(page, 1500);
  await startAgent(page, B);
  await row(page, A).click();
  await settle(page, 1500);
  await startAgent(page, A);

  await expect(page.getByRole("group", { name: "Claude 3 terminal" })).toBeVisible();
  expect(await order(page, ["Claude 1", "Claude 2", "Claude 3"])).toEqual([
    "Claude 1",
    "Claude 3",
    "Claude 2",
  ]);
  await page.setViewportSize({ width: 2000, height: 900 });
  await settle(page, 800);
  await capture(page, {
    name: "39-terminal-workspace-group-01-agents",
    title: "Two agents in one workspace, one in another",
    screen: true,
    expectations: [
      `Claude 1 and Claude 3 (both ${A}) sit side by side`,
      `Claude 2 (${B}) is last in the row, not between them`,
    ],
  });
});
