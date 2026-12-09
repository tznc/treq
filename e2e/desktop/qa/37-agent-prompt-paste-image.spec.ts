// Pasting a copied image into the "Start a new agent session" prompt: the
// image is saved to a temp file and shows as a thumbnail above the text; its
// path goes to the agent on Send, never into the text. Text still pastes as text. The X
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

test("agent prompt: a pasted image shows as a thumbnail", async ({ page }) => {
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
  await expect(page.getByRole("img", { name: "Image 1" })).toBeVisible();
  await capture(page, {
    name: "37-agent-prompt-paste-image",
    title: "Agent prompt: a pasted image as a thumbnail",
    screen: true,
    rest: false,
    expectations: [
      "A small thumbnail of the pasted image, with a remove button in its corner, sits below the prompt text and above the Add/agent toolbar",
      "The prompt text reads only 'Match this screenshot: ' with no file path",
      "No error toast shows; the Send button is enabled",
    ],
  });

  await page.getByRole("button", { name: "Remove image 1" }).click();
  await settle(page, 600);
  await expect(page.getByRole("img", { name: "Image 1" })).toHaveCount(0);
  await capture(page, {
    name: "37-agent-prompt-remove-image",
    title: "Agent prompt: the thumbnail removed",
    screen: true,
    rest: false,
    expectations: [
      "No thumbnail remains; the prompt box is back to its height without images",
      "The prompt text still reads 'Match this screenshot: '",
    ],
  });
});
