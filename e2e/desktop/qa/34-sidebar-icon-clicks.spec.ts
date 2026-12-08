// Sidebar icon buttons clicked with the real X pointer, after resting on
// them long enough for their tooltip to open, as a person does.
import { execFileSync } from "node:child_process";
import { expect, type Page, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, row, xPointer } from "./helpers.ts";

/** Rests the real pointer on `name`'s centre for `rest` ms, then clicks. */
async function restAndClick(
  page: Page,
  name: string,
  rest: number,
): Promise<void> {
  const box = await page.getByRole("button", { name }).first().boundingBox();
  if (!box) throw new Error(`no ${name} button`);
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  // Rest 0 clicks on arrival, before the 200ms tooltip delay.
  if (rest === 0) return xPointer(page, x, y, 1);
  await xPointer(page, x, y);
  await page.waitForTimeout(rest);
  execFileSync("xdotool", ["click", "1"]);
  await page.waitForTimeout(600);
}

for (const rest of [0, 1500]) {
  test(`sidebar-icon-clicks: New workspace opens after ${rest}ms rest`, async ({
    page,
  }) => {
    await home(page);
    await restAndClick(page, "New workspace…", rest);
    await capture(page, {
      name: `34-sidebar-icon-clicks-new-${rest}`,
      screen: true,
      expectations: ["The New workspace dialog is open"],
    });
    await expect(
      page.getByRole("heading", { name: "New workspace" }),
    ).toBeVisible();
    await page.keyboard.press("Escape");
  });

  test(`sidebar-icon-clicks: Command palette opens after ${rest}ms rest`, async ({
    page,
  }) => {
    await home(page);
    await restAndClick(page, "Command palette", rest);
    await expect(
      page.getByRole("textbox", { name: "Type a command or search…" }),
    ).toBeVisible();
    await page.keyboard.press("Escape");
  });
}

test("sidebar-icon-clicks: a row button's tooltip draws in the window", async ({
  page,
}) => {
  await home(page);
  // Workspace rows moved their actions to the right-click menu; the home row keeps them.
  const branch = row(page, "main").first();
  const rowBox = await branch.boundingBox();
  if (!rowBox) throw new Error("no home row");
  await xPointer(page, rowBox.x + 40, rowBox.y + rowBox.height / 2);
  const shell = branch.getByRole("button", { name: "Open shell" });
  const box = await shell.boundingBox();
  if (!box) throw new Error("no Open shell button");
  // The button's lower edge, where the old tooltip window covered it.
  await xPointer(page, box.x + box.width / 2, box.y + box.height - 2);
  await page.waitForTimeout(800);
  const tooltip = page.getByRole("tooltip", { name: "Open shell" });
  await expect(tooltip).toBeVisible();
  await expect(shell).toBeVisible();
  await capture(page, {
    name: "34-sidebar-icon-clicks-row-tooltip",
    rest: false,
    clip: { x: 0, y: rowBox.y - 60, width: 420, height: 160 },
    expectations: [
      "An 'Open shell' tooltip sits just below the row's terminal icon, centred on it, not clipped by the sidebar",
      "The row's three action icons are still shown while the tooltip is open",
    ],
  });
  execFileSync("xdotool", ["click", "1"]);
  await page.waitForTimeout(600);
  await capture(page, {
    name: "34-sidebar-icon-clicks-after-shell-click",
    rest: false,
    expectations: ["The click opened a shell"],
  });
  await expect(tooltip).toBeHidden();
});

test("sidebar-icon-clicks: a workspace row's tooltip reaches past the sidebar", async ({
  page,
}) => {
  await home(page);
  const rowBox = await row(page, "feat/empty-event-message").boundingBox();
  if (!rowBox) throw new Error("no workspace row");
  await xPointer(page, rowBox.x + 40, rowBox.y + rowBox.height / 2);
  await page.waitForTimeout(800);
  const tooltip = page.getByRole("tooltip");
  await expect(tooltip).toBeVisible();
  await capture(page, {
    name: "34-sidebar-icon-clicks-branch-tooltip",
    rest: false,
    clip: { x: 0, y: rowBox.y - 60, width: 700, height: 200 },
    expectations: [
      "A branch tooltip (branch icon, feat/empty-event-message in mono) sits right of the row, over the main screen, not clipped at the sidebar's edge",
    ],
  });
});
