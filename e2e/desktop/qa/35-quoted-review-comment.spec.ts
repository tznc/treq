// A GitHub review comment quoted into the local review says so: after the
// quote is saved, the comment shows a "Quoted in your review" pill and the
// saved comment sits under its thread.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, settle } from "./helpers.ts";

test("quoted-review-comment: the quoted comment shows a pill", async ({ page }) => {
  await openWorkspace(page, "feat/empty-event-message");
  await openTab(page, "Changes");
  await settle(page, 1500);
  await page.getByRole("button", { name: "packages/web/src/lib/client.ts", exact: true }).click();
  await settle(page, 1500);
  await page.getByRole("button", { name: "Show review thread" }).first().click();
  await settle(page, 800);
  const pill = page.getByText("Quoted in your review", { exact: true });
  await expect(pill).toHaveCount(0);
  await page.getByRole("button", { name: "Quote" }).first().click();
  const input = page.getByRole("textbox", { name: "Add a comment…" });
  await expect(input).toBeVisible();
  await input.fill("Agreed, will fix");
  await settle(page, 400);
  await capture(page, {
    name: "35-quoted-01-draft",
    title: "Before save: the quote box is open, no pill yet",
    expectations: [
      "The comment box sits under the quoted review thread, headed 'Quoting @<author>'",
      "No 'Quoted in your review' pill on any GitHub comment",
    ],
  });
  await page.getByRole("button", { name: "Add comment", exact: true }).click();
  await expect(pill.first()).toBeVisible();
  // The saved quote sits under the thread it quotes, like a reply.
  const quoted = await page.getByRole("group", { name: "Comment by zoe" }).boundingBox();
  const saved = await page.getByRole("button", { name: "Edit comment" }).boundingBox();
  expect(saved!.y).toBeGreaterThanOrEqual(quoted!.y + quoted!.height);
  // It says it is a pending local comment, and shows what it quotes.
  await expect(page.getByText("Pending review comment", { exact: true })).toBeVisible();
  await expect(page.getByRole("group", { name: "Quoting @zoe" })).toHaveCount(1);
  await settle(page, 600);
  await capture(page, {
    name: "35-quoted-02-saved",
    title: "After save: the quoted GitHub comment shows the pill",
    expectations: [
      "The quoted GitHub comment's header shows a violet 'Quoted in your review' pill after the GitHub icon",
      "The saved local comment sits directly under @zoe's thread: a violet 'Pending review comment' pill, then 'Quoting @zoe' over the quoted text, then 'Agreed, will fix'",
      "Other GitHub comments show no pill",
    ],
  });
});
