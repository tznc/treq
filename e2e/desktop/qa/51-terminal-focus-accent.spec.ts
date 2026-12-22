// The focused terminal column: its header keeps its blue fill, with no
// separate accent bar drawn over the header's top edge.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, pickFromMenu, row, settle } from "./helpers.ts";

const BRANCH = "feat/keyvalues-cache";

test("terminal: focused column has no top accent bar", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Start agent");
  await settle(page, 3000);
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Open shell");
  await settle(page, 2500);
  await page.mouse.click(1000, 780); // focus the shell (rightmost column)
  await settle(page, 800);
  await expect(page.getByRole("button", { name: "Maximize" })).toBeVisible();
  await capture(page, {
    name: "51-terminal-focus-accent",
    title: "Focused terminal column header",
    clip: { x: 0, y: 560, width: 1400, height: 110 },
    expectations: [
      "The focused Shell header keeps its blue fill",
      "No brighter 2px bar runs along the top edge of the focused header",
      "The unfocused agent header keeps its plain background",
    ],
  });
});
