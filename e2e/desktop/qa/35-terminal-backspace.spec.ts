// Backspace, alone and with each modifier, erases from a zsh line in the
// terminal: no deleted character is left on screen under the cursor.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, row, settle } from "./helpers.ts";

const BRANCH = "feat/keyvalues-cache";
const LINE = 'curl -s -H "Authorization: Bearer $(cat .t)" \\';

test.describe.configure({ mode: "serial" });

const KEYS = [
  ["plain", "Backspace", "the trailing `\\`"],
  ["shift", "Shift+Backspace", "the trailing `\\`"],
  ["ctrl", "Control+Backspace", "the trailing `\\`"],
  ["alt", "Alt+Backspace", "the last word, `\\`"],
  ["meta", "Meta+Backspace", "the whole line"],
] as const;

test("terminal-backspace: erases with every modifier in zsh", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await row(page, BRANCH).getByRole("button", { name: "Open shell" }).click();
  await settle(page, 2500);
  await page.getByRole("button", { name: "Maximize" }).first().click();
  await settle(page, 1000);
  await page.mouse.click(700, 450);
  // A themed prompt like the reporter's: colours and a non-ASCII `»`.
  await page.keyboard.type(
    "exec env -u EDITOR PS1=$'%F{cyan}supabase/o11y-team-tools%f %F{8}[main]%f \\u00bb ' zsh -f\n",
  );
  await settle(page, 1500);
  await page.keyboard.type("clear\n");
  await settle(page, 800);

  for (const [name, key, erased] of KEYS) {
    await page.keyboard.type(LINE);
    await settle(page, 400);
    await page.keyboard.press(key);
    // Blur so the cursor draws as a steady outline, not a blinking bar.
    await page.mouse.click(150, 800);
    await settle(page, 600);
    await capture(page, {
      name: `35-terminal-backspace-${name}`,
      title: `${key} at the end of a zsh line`,
      expectations: [
        `${key} erased ${erased}: it is no longer drawn on the prompt row`,
        "The outlined cursor sits on an empty cell right after the remaining text",
      ],
    });
    await page.mouse.click(700, 450);
    await page.keyboard.press("Control+U");
    await page.keyboard.type("\n");
    await settle(page, 400);
  }
  await expect(page.getByRole("button", { name: "Restore" }).first()).toBeVisible();
});
