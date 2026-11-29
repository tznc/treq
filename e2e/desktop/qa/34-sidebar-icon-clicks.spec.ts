// Sidebar icon buttons clicked with the real X pointer, after resting on
// them long enough for their tooltip to open, as a person does.
import { execFileSync } from "node:child_process";
import { expect, type Page, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, xPointer } from "./helpers.ts";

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
