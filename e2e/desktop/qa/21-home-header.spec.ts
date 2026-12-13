// The home header: branch and target, Rebase, and no New workspace… button.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, settle } from "./helpers.ts";

test("home-header: no New workspace… button", async ({ page }) => {
  await home(page);
  await settle(page, 1500);
  await expect(page.getByTestId("workspace-header")).toBeVisible();
  await capture(page, {
    name: "21-home-header",
    title: "Home header without New workspace…",
    expectations: [
      "Header shows the home branch and the sync button, nothing between them",
      "No New workspace… button in the header",
      "Code, Commits and Changes tabs sit below the header",
    ],
  });
  await expect(page.getByTestId("workspace-stack")).toHaveCount(0);
});
