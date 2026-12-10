// Ctrl/Cmd+Enter in a focused terminal opens a fresh one like it: a shell in
// the same directory, or an agent of the same kind in the same workspace.
import { expect, type Page, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, mod, openTab, pickFromMenu, settle } from "./helpers.ts";
import { recordPane } from "./record.ts";

// The sidebar names a workspace by its title.
const BRANCH = "feat: keyvalues cache";

/** The sidebar row, drawn before the commit rows that share its name. */
const row = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true }).first();

async function openWorkspace(page: Page, name: string): Promise<void> {
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await expect(row(page, name)).toBeVisible({ timeout: 60_000 });
  await row(page, name).click();
  await expect(page.getByRole("button", { name, exact: true, selected: true }).first()).toBeVisible();
  await settle(page, 800);
}

test.describe.configure({ mode: "serial" });

test("terminal duplicate: shell, then agent", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Open shell");
  await settle(page, 2500);
  const shells = page.getByRole("group", { name: "Shell terminal" });
  await expect(shells).toHaveCount(1);
  await shells.first().click();
  await page.keyboard.press(`${mod}+Enter`);
  await settle(page, 2500);
  await expect(shells).toHaveCount(2);
  await page.keyboard.type("pwd\n");
  await settle(page, 1000);
  await capture(page, {
    name: "25-terminal-duplicate-01-shell",
    title: "After Ctrl+Enter in a shell",
    expectations: [
      "Two Shell columns show, both for feat: keyvalues cache",
      "The new (right) shell has focus and its `pwd` prints the workspace's directory",
      "The first shell shows no stray blank prompt from the shortcut",
    ],
  });

  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Start agent");
  await settle(page, 3000);
  const agent = page.getByRole("group", { name: "Claude 1 terminal" });
  await agent.click();
  await page.keyboard.press(`${mod}+Enter`);
  await settle(page, 3000);
  await expect(page.getByRole("group", { name: "Claude 2 terminal" })).toBeVisible();
  await capture(page, {
    name: "25-terminal-duplicate-02-agent",
    title: "After Ctrl+Enter in an agent",
    expectations: [
      "A second Claude agent column (Claude 2) shows beside Claude 1",
      "Both agent headers name feat: keyvalues cache",
    ],
  });
});

test("terminal duplicate: on the shortcuts sheet", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await page.keyboard.press("Shift+?");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  // The sheet's rows draw as text only: the capture shows the new row.
  await settle(page, 800);
  await capture(page, {
    name: "25-terminal-duplicate-03-sheet",
    title: "Keyboard shortcuts: the Terminal group",
    screen: true,
    rest: false,
    expectations: ["The Terminal group lists 'Duplicate selected terminal' with Ctrl + Enter"],
  });
  await page.keyboard.press("Escape");
});

// The new column widens from nothing, so the divider glides over, as its
// header and terminal slide in from the right (`qa/record.ts`).
test("terminal duplicate: the new column eases in", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Open shell");
  await settle(page, 2500);
  await page.getByRole("group", { name: "Shell terminal" }).first().click();
  await settle(page, 800);
  await recordPane(page, {
    name: "25-terminal-duplicate-04-enter",
    title: "Ctrl+Enter: the new shell column slides in",
    ms: 220,
    expectations: [
      "The divider glides left as the new column widens from nothing",
      "The new column's header and terminal slide in ~48px from the right while fading in",
      "The motion is quick (about 220ms) and ends with the column flush with its neighbour",
    ],
  }, () => page.keyboard.press(`${mod}+Enter`));
  await expect(page.getByRole("group", { name: "Shell terminal" })).toHaveCount(2);
});
