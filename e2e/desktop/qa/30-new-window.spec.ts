// File > New Window: Cmd/Ctrl+Shift+N opens a start-screen window, and the
// "?" sheet lists it in place of Stack on this.
import { execFileSync } from "node:child_process";
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, mod, settle } from "./helpers.ts";

/** Visible top-level Treq windows. */
function treqWindows(): string[] {
  try {
    return execFileSync("xdotool", ["search", "--onlyvisible", "--name", "^Treq"])
      .toString()
      .trim()
      .split("\n")
      .filter(Boolean);
  } catch {
    // xdotool exits 1 when no window matches.
    return [];
  }
}

test("new-window: the shortcut sheet lists New Window", async ({ page }) => {
  await home(page);
  await page.keyboard.press("Shift+?");
  const sheet = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(sheet).toBeVisible();
  await expect(sheet.getByText("New window", { exact: true })).toBeVisible();
  await expect(sheet.getByText("Stack on this…")).toHaveCount(0);
  await settle(page, 800);
  await capture(page, {
    name: "30-new-window-shortcut-sheet",
    title: "Keyboard shortcuts sheet",
    screen: true,
    rest: false,
    expectations: [
      "Global lists New window with Ctrl Shift N",
      "Stack on this is not on the sheet",
    ],
  });
  await page.keyboard.press("Escape");
});

test("new-window: Cmd/Ctrl+Shift+N opens a window", async ({ page }) => {
  await home(page);
  const before = treqWindows().length;
  await page.keyboard.press(`${mod}+Shift+N`);
  await settle(page, 3000);
  await capture(page, {
    name: "30-new-window-after-shortcut",
    title: "After Ctrl+Shift+N",
    screen: true,
    rest: false,
    expectations: ["A second Treq window on the start screen"],
  });
  expect(treqWindows().length).toBe(before + 1);
});
