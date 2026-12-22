// A GitHub review comment quoted into the local review: the saved comment sits
// under its thread, the GitHub comment gets no pill, and the quote shows two
// lines until a click opens it in full.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { openTab, openWorkspace, settle } from "./helpers.ts";

test("quoted-review-comment: the saved quote folds to two lines", async ({ page }) => {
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
      "The comment box sits under the quoted review thread, its quote shown with no 'Quoting @<author>' heading",
      "The quote shows at most two lines, ending in an ellipsis if longer",
      "No 'Quoted in your review' pill on any GitHub comment",
    ],
  });
  await page.getByRole("button", { name: "Add comment", exact: true }).click();
  await expect(page.getByRole("button", { name: "Edit comment" })).toBeVisible();
  await expect(pill).toHaveCount(0);
  // The saved quote sits under the thread it quotes, like a reply.
  const quoted = await page.getByRole("group", { name: "Comment by zoe" }).boundingBox();
  const saved = await page.getByRole("button", { name: "Edit comment" }).boundingBox();
  expect(saved!.y).toBeGreaterThanOrEqual(quoted!.y + quoted!.height);
  // It says it is a pending local comment, and shows what it quotes.
  await expect(page.getByText("Pending review comment", { exact: true })).toBeVisible();
  const fold = page.getByRole("button", { name: "Expand quote" });
  await expect(fold).toHaveCount(1);
  await expect(page.getByText("Quoting @zoe", { exact: true })).toHaveCount(0);
  await settle(page, 600);
  await capture(page, {
    name: "35-quoted-02-saved",
    title: "After save: the quote is folded to two lines",
    expectations: [
      "The saved local comment sits directly under @zoe's thread: a violet 'Pending review comment' pill, the quote, then 'Agreed, will fix'",
      "The quote shows at most two lines with no 'Quoting @zoe' heading",
      "No GitHub comment shows a 'Quoted in your review' pill",
    ],
  });
  await fold.hover();
  await settle(page, 1200);
  await capture(page, {
    name: "35-quoted-02b-quote-tooltip",
    title: "Hovering the quote: its tooltip says a click expands it",
    screen: true,
    expectations: ["A 'Click to expand quote' tooltip shows above the quote, not 'Click to edit'"],
  });
  const folded = (await fold.boundingBox())!.height;
  await fold.click();
  const open = page.getByRole("button", { name: "Collapse quote" });
  await expect(open).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Edit comment" })).toBeVisible();
  expect((await open.boundingBox())!.height).toBeGreaterThan(folded);
  await settle(page, 600);
  await capture(page, {
    name: "35-quoted-03-expanded",
    title: "After a click: the quote shows in full",
    expectations: [
      "The quote shows its full text, taller than before",
      "The comment did not switch into its edit box",
    ],
  });
  const card = page.getByRole("button", { name: "Edit comment" });
  const tall = (await card.boundingBox())!.height;
  await page.getByRole("button", { name: "Collapse comment" }).click();
  await expect(page.getByRole("button", { name: "Expand comment" })).toHaveCount(1);
  await expect(page.getByRole("button", { name: /^(Expand|Collapse) quote$/ })).toHaveCount(0);
  expect((await card.boundingBox())!.height).toBeLessThan(tall);
  await settle(page, 600);
  await capture(page, {
    name: "35-quoted-04-collapsed",
    title: "Collapsed: the pending comment folds to its header",
    expectations: [
      "The pending comment shows a right chevron, the 'Pending review comment' pill and one line of 'Agreed, will fix'",
      "The quote is hidden",
    ],
  });
  await page.getByRole("button", { name: "Expand comment" }).click();
  await expect(page.getByRole("button", { name: "Collapse quote" })).toHaveCount(1);
});
