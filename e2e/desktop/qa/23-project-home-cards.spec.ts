// Home's Code tab: every repository card is the same size, however many
// workspaces each lists.
import { expect, test } from "@playwright/test";
import { capture } from "./capture.ts";
import { home, ready, settle } from "./helpers.ts";

test("project home: cards are equal size", async ({ page }) => {
  await ready(page);
  await settle(page, 2500);
  await home(page);
  await page.getByRole("button", { name: "Home", exact: true }).click();
  await settle(page, 2000);
  const card = (name: string) => page.getByRole("button", { name: `Open ${name}`, exact: true });
  const [a, b] = await Promise.all([
    card("lorem-ipsum/event-bus").boundingBox(),
    card("docs-site").boundingBox(),
  ]);
  expect(a?.height).toBeGreaterThan(0);
  expect(a?.height).toBe(b?.height);
  expect(a?.width).toBe(b?.width);
  await capture(page, {
    name: "23-project-home-cards-01",
    title: "Home › Code: repository cards",
    expectations: [
      "Two cards: lorem-ipsum/event-bus and docs-site, with different workspace counts",
      "Both cards are the same width and height",
    ],
  });
});
