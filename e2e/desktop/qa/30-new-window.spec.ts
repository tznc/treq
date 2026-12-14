// New window: Cmd/Ctrl+Shift+N opens a start-screen window (File > New
// Window on macOS, the app's own shortcut elsewhere), and the "?" sheet
// lists it in place of Stack on this.
import { expect, test } from "@playwright/test";
import { windowPage } from "../fixture.ts";
import { capture } from "./capture.ts";
import { home, mod, settle } from "./helpers.ts";

test("new-window: the shortcut sheet lists New window", async ({ page }) => {
  await home(page);
  await page.keyboard.press("Shift+?");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  await settle(page, 800);
  await capture(page, {
    name: "30-new-window-01-shortcut-sheet",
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

test("new-window: Cmd/Ctrl+Shift+N opens a start-screen window", async ({ page, context }) => {
  await home(page);
  await page.keyboard.press(`${mod}+Shift+N`);
  const second = await windowPage(context);
  await second.setViewportSize({ width: 1400, height: 900 });
  await expect(second.getByRole("button", { name: "Open repository…" })).toBeVisible({
    timeout: 30_000,
  });
  await settle(second, 1500);
  await capture(second, {
    name: "30-new-window-02-from-shortcut",
    title: "New window from Ctrl+Shift+N",
    screen: true,
    expectations: ["The new window shows the start screen: machines and recent repositories"],
  });
});
