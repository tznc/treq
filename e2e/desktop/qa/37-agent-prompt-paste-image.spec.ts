// Pasting a copied image into the "Start a new agent session" prompt: the
// image is saved to a temp file and its quoted path goes in the prompt, as
// the Attach menu does for picked files. Text still pastes as text. The X
// clipboard is set with xclip, which stays behind to serve it.
import { execFileSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { focusMain, mod, settle } from "./helpers.ts";

const IMAGE = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../../assets/combined-horizontal.png",
);

function copyImage(): void {
  execFileSync("xclip", ["-selection", "clipboard", "-t", "image/png", "-i", IMAGE], {
    stdio: "ignore",
  });
}

function copyText(text: string): void {
  execFileSync("xclip", ["-selection", "clipboard"], {
    input: text,
    stdio: ["pipe", "ignore", "ignore"],
  });
}

test("agent prompt: pasting an image attaches its path", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await expect(page.getByRole("button", { name: "Command palette" })).toBeVisible({
    timeout: 60_000,
  });
  await page.keyboard.press(`${mod}+i`);
  await expect(page.getByRole("dialog", { name: "Start a new agent session" })).toBeVisible();
  const task = page.getByRole("textbox", { name: "Describe a task…" }).last();
  await task.fill("");
  await settle(page, 500);

  copyText("Match this screenshot: ");
  await page.keyboard.press(`${mod}+v`);
  copyImage();
  await page.keyboard.press(`${mod}+v`);
  await settle(page, 1000);
  await capture(page, {
    name: "37-agent-prompt-paste-image",
    title: "Agent prompt: text, then a copied image, pasted",
    screen: true,
    rest: false,
    expectations: [
      "The prompt reads 'Match this screenshot: ' followed by a quoted path ending in treq-pasted-images/paste-<uuid>.png",
      "No error toast shows; the Send button is enabled",
    ],
  });
});
