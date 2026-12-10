// Focus moving between terminal columns eases over: the top accent bar grows
// from the middle of the column taking focus and shrinks on the one giving
// it up, while their header fills cross-fade (`qa/record.ts`).
import { expect, test } from "@playwright/test";
import { mod, openTab, openWorkspace, pickFromMenu, row, settle } from "./helpers.ts";
import { recordPane } from "./record.ts";

const BRANCH = "feat/keyvalues-cache";

test("terminal focus: moving focus between columns eases over", async ({ page }) => {
  await openWorkspace(page, BRANCH);
  await openTab(page, "Commits");
  await row(page, BRANCH).hover();
  await pickFromMenu(page, row(page, BRANCH), "Open shell");
  await settle(page, 2500);
  const shells = page.getByRole("group", { name: "Shell terminal" });
  await shells.first().click();
  await page.keyboard.press(`${mod}+Enter`);
  await settle(page, 2500);
  await expect(shells).toHaveCount(2);

  await recordPane(page, {
    name: "26-terminal-focus-01-click",
    title: "Clicking the left shell moves focus from the right one",
    ms: 150,
    expectations: [
      "The blue accent bar shrinks to the middle of the right column as it grows from the middle of the left one",
      "The right header's blue fill fades out as the left header's fades in",
      "About 150ms; nothing jumps or resizes",
    ],
  }, () => shells.first().click());
});
