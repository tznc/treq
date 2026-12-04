// Archive a workspace of a repository that is not on screen: its row menu
// offers Archive Workspace, and picking it removes the row.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, popupBox, ready, row, settle, xPointer } from "./helpers.ts";

const DOCS = "docs/getting-started";

test("archive-supporting: unselected repo's workspace can be archived", async ({ page }) => {
  await ready(page);
  await home(page);
  await expect(row(page, DOCS)).toBeVisible();
  await row(page, DOCS).click({ button: "right" });
  await settle(page, 1000);
  await capture(page, {
    name: "27-01-unselected-repo-workspace-menu",
    title: "Workspace menu of docs-site's workspace while event-bus is selected",
    screen: true,
    rest: false,
    expectations: [
      "event-bus stays the selected repository",
      "The menu on docs/getting-started ends with a red Archive Workspace item",
    ],
  });

  const menu = popupBox();
  if (!menu) throw new Error("no menu");
  // Archive Workspace is the last item.
  await xPointer(page, menu.x + 40, menu.y + menu.h - 18, 1);
  await settle(page, 2500);
  await expect(row(page, DOCS)).toHaveCount(0);
  await capture(page, {
    name: "27-02-unselected-repo-workspace-archived",
    title: "docs/getting-started archived",
    screen: true,
    rest: false,
    expectations: [
      "docs/getting-started is gone from docs-site's group",
      "A 'Workspace archived' toast shows",
    ],
  });
});
