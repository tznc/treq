// `treq send` file thumbnails are short, wide chips with centered names.
import { expect, test } from "@playwright/test";
import { appBinary } from "../env.ts";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, pickFromMenu, row, settle } from "./helpers.ts";

const BRANCH = "feat/keyvalues-cache";

test("send thumbnail: short chip, centered name", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Open shell");
  await settle(page, 2500);
  await page.mouse.click(1000, 780);
  await page.keyboard.type("PS1='$ '; echo hi > privacy.md; echo hi > a.txt; echo hi > treq-force-rebase-handoff.md\n");
  await page.keyboard.type(
    `for f in privacy.md a.txt treq-force-rebase-handoff.md; do '${appBinary}' send $f; done; clear\n`,
  );
  await settle(page, 1500);
  await capture(page, {
    name: "27-send-thumbnail-chips",
    title: "Attachment chips: short, centered names",
    expectations: [
      "Each file chip is wider than it is tall and sits close under the terminal header",
      "privacy.md and a.txt are centered under their icons",
      "The long name shows its start and ends in an ellipsis inside the chip",
    ],
  });
});

test("send thumbnail: opaque over a dimmed terminal", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Open shell");
  await settle(page, 2500);
  await page.mouse.click(1000, 780);
  await page.keyboard.type("PS1='$ '; echo hi > notes.md; echo hi > a.txt\n");
  await page.keyboard.type(`for f in notes.md a.txt; do '${appBinary}' send $f; done\n`);
  // Text under the chips, so see-through would show it.
  await page.keyboard.type("for i in $(seq 1 40); do echo \"line $i: the quick brown fox jumps over the lazy dog\"; done\n");
  await settle(page, 1500);
  // Another workspace on screen dims this one's terminal.
  await openWorkspace(page, "feat/alerting-logs");
  await page.mouse.move(5, 5);
  await settle(page, 1000);
  await expect(page.getByRole("group", { name: "Shell terminal" }).first()).toBeVisible();
  await capture(page, {
    name: "27-send-thumbnail-dimmed",
    title: "Attachment chips over a dimmed terminal",
    expectations: [
      "The terminal behind the chips is dimmed",
      "Each chip's background is solid: no terminal text shows through it",
      "The chips read as dimmed too, matching the terminal",
    ],
  });
});
