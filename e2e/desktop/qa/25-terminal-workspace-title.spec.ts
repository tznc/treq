// An agent column's workspace chip shows the workspace's title, not its
// branch, and follows the title when it is edited on the Code tab. A title
// takes the header's free space, and ends in an ellipsis once that runs out;
// hovering shows it whole.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { mod, openTab, openWorkspace, pickFromMenu, row, settle } from "./helpers.ts";

const BRANCH = "feat/empty-event-message";
const TITLE = "Handle empty event messages without dropping the whole batch";

test.describe.configure({ mode: "serial" });

test("terminal workspace title: the agent chip names the workspace's title", async ({
  page,
}) => {
  await openWorkspace(page, BRANCH);
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Start agent");
  await settle(page, 3000);
  await capture(page, {
    name: "25-terminal-workspace-title-branch",
    title: "Agent header before the workspace has a title",
    clip: { x: 0, y: 560, width: 1400, height: 110 },
    expectations: [
      "The agent header's chip reads the branch, feat/empty-event-message",
    ],
  });

  // Title the workspace on the Code tab, with the pane collapsed so the
  // title shows; the open agent's chip follows.
  await page.getByRole("button", { name: "Collapse", exact: true }).click();
  await openTab(page, "Code");
  await settle(page, 1500);
  await page.getByRole("button", { name: "Edit workspace title" }).click();
  await settle(page, 400);
  await page.keyboard.press(`${mod}+a`);
  await page.keyboard.type(TITLE);
  await page.keyboard.press("Enter");
  await settle(page, 2000);
  await page.getByRole("button", { name: "Expand", exact: true }).click();
  await settle(page, 1000);

  await expect(
    page.getByRole("group", { name: "Claude 1 terminal" }),
  ).toBeVisible();
  await capture(page, {
    name: "25-terminal-workspace-title-chip",
    title: "Agent header after the workspace is titled",
    clip: { x: 0, y: 560, width: 1400, height: 110 },
    expectations: [
      "The agent header's chip now starts with the workspace title, not feat/empty-event-message",
      "The whole title shows: the header has room for it",
    ],
  });

  // The chip sits right of the "Claude 1" title in the header.
  await page.mouse.move(470, 617);
  await settle(page, 1200);
  await capture(page, {
    name: "25-terminal-workspace-title-tooltip",
    title: "Hovering the chip shows the full title",
    screen: true,
    rest: false,
    expectations: ["A tooltip by the chip shows the full workspace title"],
  });
});

test("terminal workspace title: a narrow header truncates the chip before its buttons", async ({
  page,
}) => {
  // A second agent splits the pane, so each header gets half the width.
  await row(page, TITLE).hover();
  await pickFromMenu(page, row(page, TITLE), "Start agent");
  await settle(page, 3000);
  await page.mouse.move(5, 5);
  await settle(page, 500);
  await capture(page, {
    name: "25-terminal-workspace-title-narrow",
    title: "Two agent columns: each header is narrow",
    expectations: [
      "Each agent header's workspace chip ends in an ellipsis",
      "The chip stops before the header's search and close buttons; nothing overlaps them",
    ],
  });
  const group = await page
    .getByRole("group", { name: "Claude 1 terminal" })
    .boundingBox();
  const chip = await page
    .getByRole("group", { name: "Claude 1 terminal" })
    .getByRole("button", { name: `Go to ${TITLE}` })
    .boundingBox();
  expect(group && chip).toBeTruthy();
  // The search and close buttons take the header's last ~80px.
  expect(chip!.x + chip!.width).toBeLessThan(group!.x + group!.width - 80);
});

test("terminal workspace title: a session named after a long prompt", async ({ page }) => {
  const prompt = "investigate how the current alert manager preset alerts on resource exhaustion";
  for (const name of ["Claude 1 terminal", "Claude 2 terminal"]) {
    await page
      .getByRole("group", { name })
      .getByRole("button", { name: "Close terminal" })
      .click();
    await settle(page, 800);
  }
  await page.keyboard.press(`${mod}+i`);
  await expect(page.getByRole("dialog", { name: "Start a new agent session" })).toBeVisible();
  await page.getByRole("textbox", { name: "Describe a task…" }).last().fill(prompt);
  await page.getByRole("button", { name: "Send" }).click();
  await settle(page, 3000);
  await capture(page, {
    name: "25-terminal-workspace-title-prompt",
    title: "Agent session named after a long prompt",
    expectations: [
      "The session title runs past 47 characters and ends in an ellipsis only where the header runs out of room",
      "The long workspace chip shares the row and stops before the search button",
    ],
  });
  await expect(page.getByRole("group", { name: `${prompt} terminal` })).toBeVisible();
});
