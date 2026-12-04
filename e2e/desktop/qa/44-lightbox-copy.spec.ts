// The lightbox's copy button copies a text attachment's text, and its
// title copies the file's path, saying so in a tooltip on hover.
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { capture } from "./capture.ts";
import { focusMain, openTab, row, settle } from "./helpers.ts";

// Sidebar rows name a workspace by its title.
const WORKSPACE = "feat: keyvalues cache";

test("lightbox copy: text from the button, path from the title", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await expect(row(page, WORKSPACE)).toBeVisible({ timeout: 60_000 });
  await row(page, WORKSPACE).first().click();
  await settle(page, 800);
  await openTab(page, "Commits");
  const sidebar = row(page, WORKSPACE).first();
  await sidebar.hover();
  await sidebar.getByRole("button", { name: "Open shell" }).click();
  await settle(page, 2500);
  await page.mouse.click(1000, 780);
  await page.keyboard.type("PS1='$ '; printf 'first\\nsecond\\nthird\\n' > notes.txt\n");
  await page.keyboard.type(`'${appBinary}' send notes.txt; clear\n`);
  await settle(page, 1500);
  await page.getByRole("button", { name: "Open notes.txt" }).click();
  await settle(page, 1000);
  const title = page.getByRole("button", { name: "Copy path" });
  await expect(page.getByRole("button", { name: "Copy text" })).toBeVisible();
  await title.hover();
  await settle(page, 1500);
  await capture(page, {
    name: "44-lightbox-copy-01-title-tooltip",
    title: "Hovering the file name",
    screen: true,
    rest: false,
    expectations: [
      "A tooltip reading 'Click to copy path' shows above the file name notes.txt",
      "The file name sits in its own rounded pill, styled like the actions pill",
      "The actions pill holds copy, reveal and close buttons",
    ],
  });
  await page.getByRole("button", { name: "Copy text" }).click();
  await settle(page, 600);
  await capture(page, {
    name: "44-lightbox-copy-02-copy-text",
    title: "After clicking the copy button",
    screen: true,
    expectations: ["A toast reads 'Text copied'"],
  });
  await title.click();
  await settle(page, 600);
  await capture(page, {
    name: "44-lightbox-copy-03-copy-path",
    title: "After clicking the file name",
    screen: true,
    expectations: ["A toast reads 'Asset path copied'"],
  });
});
