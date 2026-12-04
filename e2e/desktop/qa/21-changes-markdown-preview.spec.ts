// A Markdown file's card in the Changes diff switches between its diff
// (Code) and the file drawn as Markdown (Preview).
import { appendFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { fixture } from "../fixture.ts";
import { focusMain, openTab, row, settle } from "./helpers.ts";

test("changes markdown preview: README.md toggles between diff and preview", async ({ page }) => {
  appendFileSync(
    join(fixture().repo, "README.md"),
    "\n## Alerting\n\nAlerts fire when **error logs** spike:\n\n- `warn` at 10/min\n- `page` at 50/min\n",
  );
  await page.setViewportSize({ width: 1400, height: 900 });
  focusMain();
  await expect(page.getByRole("button", { name: "Command palette" })).toBeVisible({
    timeout: 60_000,
  });
  await row(page, "main").first().click();
  await openTab(page, "Changes");
  await settle(page, 1500);
  const preview = page.getByRole("tab", { name: "Preview" }).first();
  await expect(preview).toBeVisible();
  await capture(page, {
    name: "21-changes-markdown-preview-01-code",
    title: "README.md card: Code tab selected",
    expectations: [
      "README.md's header shows Code / Preview tabs, Code selected, left of Viewed",
      "The card shows the diff hunk with green added lines",
    ],
  });
  await preview.click();
  await settle(page, 1500);
  await capture(page, {
    name: "21-changes-markdown-preview-02-preview",
    title: "README.md card: Preview tab selected",
    expectations: [
      "Preview is selected and the card draws README.md as Markdown (headings, bold, bullet list)",
      "No diff line numbers or +/- markers in that card",
    ],
  });
  await page.getByRole("tab", { name: "Code" }).last().click();
  await settle(page, 1000);
  await capture(page, {
    name: "21-changes-markdown-preview-03-back-to-code",
    title: "README.md card: back to Code",
    expectations: ["The card shows the diff hunk again"],
  });
});
