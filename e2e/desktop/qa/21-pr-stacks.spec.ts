// Stacked pull requests (the fake gh's #418 is based on #412) grouped under
// a stack heading: in the New workspace dialog, where one toggle picks the
// whole stack, and in the GitHub view's pull request list.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, ready, settle } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

test("pr-stacks: the dialog picks a stack with one toggle", async ({ page }) => {
  await home(page);
  await page.getByRole("button", { name: "New workspace…" }).first().click();
  await expect(page.getByRole("heading", { name: "Your pull requests" })).toBeVisible();
  const stack = page.getByRole("checkbox", { name: "Stack of 2 pull requests" });
  await expect(stack).toBeVisible();
  await settle(page, 800);
  await capture(page, {
    name: "21-pr-stacks-dialog",
    title: "New workspace dialog: a stack of pull requests",
    expectations: [
      "A grey 'Stack of 2 pull requests' row with a layers icon and an empty checkbox",
      "#412 then #418 sit indented beneath it; unstacked PRs stay flush left",
    ],
  });

  await page.getByRole("checkbox", { name: /^#418/ }).click();
  await settle(page, 400);
  await capture(page, {
    name: "21-pr-stacks-dialog-mixed",
    title: "New workspace dialog: part of a stack picked",
    expectations: ["The stack row's checkbox shows a mixed dash; only #418 is checked"],
  });

  await stack.click();
  await expect(page.getByRole("checkbox", { name: /^#412/ })).toBeChecked();
  await expect(page.getByRole("checkbox", { name: /^#418/ })).toBeChecked();
  await settle(page, 400);
  await capture(page, {
    name: "21-pr-stacks-dialog-picked",
    title: "New workspace dialog: the whole stack picked",
    expectations: [
      "The stack row and both #412 and #418 are checked",
      "The footer says it will create 2 workspaces",
    ],
  });
  await page.keyboard.press("Escape");
});

test("pr-stacks: the GitHub list groups a stack", async ({ page }) => {
  await ready(page);
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  await settle(page, 1500);
  await page.mouse.click(422, 62); // Pull requests tab
  await expect(page.getByRole("heading", { name: "Stack of 2 pull requests" })).toBeVisible();
  await settle(page, 800);
  await capture(page, {
    name: "21-pr-stacks-github",
    title: "GitHub view: stacked pull requests",
    expectations: [
      "A grey 'Stack of 2 pull requests' heading with a layers icon",
      "#412 then #418 indented beneath it; other PRs flush left in their usual order",
    ],
  });
});
