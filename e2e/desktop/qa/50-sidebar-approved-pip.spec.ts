// An approved PR puts a green pip on the bottom-right corner of its
// workspace's branch icon. Unapproved and merged PRs get none.
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "@playwright/test";
import { fixture } from "../fixture.ts";
import { capture } from "./capture.ts";
import { home, ready, row, settle } from "./helpers.ts";

const overrides = () => join(fixture().home, "fake-gh-prs.json");

test.describe.configure({ mode: "serial" });
test.afterAll(() => rmSync(overrides(), { force: true }));

test("sidebar-approved-pip: approved PR rows carry a green pip", async ({ page }) => {
  test.setTimeout(180_000);
  writeFileSync(
    overrides(),
    JSON.stringify({
      "feat/event-ingest": { reviewDecision: "APPROVED" },
      "feat/keyvalues-cache": { reviewDecision: "REVIEW_REQUIRED" },
    }),
  );
  await ready(page);
  await home(page);
  // The PR poller rereads GitHub every 60s.
  await settle(page, 65_000);
  const box = await row(page, "feat/event-ingest").first().boundingBox();
  if (!box) throw new Error("row not drawn");
  await capture(page, {
    name: "50-sidebar-approved-pip",
    title: "Approved PR row next to unapproved ones",
    clip: { x: 0, y: Math.max(0, box.y - 120), width: box.x + box.width + 8, height: 280 },
    expectations: [
      "feat/event-ingest's green branch icon has a small green pip on its bottom-right corner",
      "No other row's branch icon has a pip",
      "The pip is round and separated from the icon by a thin ring in the sidebar background",
    ],
  });
});
