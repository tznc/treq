// Stacked pull requests (the fake gh's #424 is based on #415) grouped under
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
  await page.getByLabel("Search pull requests").fill("spool");
  const stack = page.getByRole("checkbox", { name: "Stack of 2 pull requests" });
  await expect(stack).toBeVisible();
  await settle(page, 800);
  await capture(page, {
    name: "21-pr-stacks-dialog",
    title: "New workspace dialog: a stack of pull requests",
    expectations: [
      "A slim, unfilled 'Stack of 2 pull requests' row with a layers icon and an empty checkbox",
      "#415 then #424 sit indented beneath it; a grey rail runs down the stack's left edge and ends after #424",
    ],
  });

  await page.getByRole("checkbox", { name: /^#424/ }).click();
  await settle(page, 400);
  await capture(page, {
    name: "21-pr-stacks-dialog-mixed",
    title: "New workspace dialog: part of a stack picked",
    expectations: ["The stack row's checkbox shows a mixed dash; only #424 is checked"],
  });

  await stack.click();
  await expect(page.getByRole("checkbox", { name: /^#415/ })).toBeChecked();
  await expect(page.getByRole("checkbox", { name: /^#424/ })).toBeChecked();
  await settle(page, 400);
  await capture(page, {
    name: "21-pr-stacks-dialog-picked",
    title: "New workspace dialog: the whole stack picked",
    expectations: [
      "The stack row and both #415 and #424 are checked",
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
  await expect(page.getByRole("heading", { name: "Stack of 2 pull requests" }).first()).toBeVisible();
  await settle(page, 800);
  await capture(page, {
    name: "21-pr-stacks-github",
    title: "GitHub view: stacked pull requests",
    expectations: [
      "A slim, unfilled 'Stack of 2 pull requests' heading with a layers icon; a grey rail runs down each stack's left edge to its last PR",
      "#415 then #424 indented beneath it; other PRs flush left in their usual order",
      "The seeded #412 / #418 stack is grouped the same way",
    ],
  });
});
